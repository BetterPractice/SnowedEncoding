package io.snowed

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.fail

@Serializable private data class Blobs(val b: ByteArray, val s: String, val d: SnowedDecimal, val u: SnowedUuid) {
    override fun equals(other: Any?) = other is Blobs && b.contentEquals(other.b) && s == other.s && d == other.d && u == other.u
    override fun hashCode() = s.hashCode()
}

@Serializable private data class OnlyN(val n: Long)

/** Writes a [Blobs] list through nested `encodeSerializableValue` calls, as a hand-written serializer would. */
private object WrappingSerializer : KSerializer<List<Blobs>> {
    private val inner = ListSerializer(Blobs.serializer())
    override val descriptor: SerialDescriptor = inner.descriptor
    override fun serialize(encoder: Encoder, value: List<Blobs>) = encoder.encodeSerializableValue(inner, value)
    override fun deserialize(decoder: Decoder): List<Blobs> = decoder.decodeSerializableValue(inner)
}

@Serializable private data class Holder(
    @Serializable(with = WrappingSerializer::class) val items: List<Blobs>,
    val tree: SnowedValue,
)

/**
 * The two Binary-family forms (§5.7.1), encoding targets (§7.4), the Document Header (§7.3)
 * and reserved type bytes (§4.5).
 */
class DocumentFormTest {
    private val f = SnowedFormat()
    private val v03 = SnowedFormat { target = EncodingTarget.V0_3 }
    private val noHeader = SnowedFormat { writeDocumentHeader = false }

    private fun hex(s: String): ByteArray = s.trim().split(Regex("\\s+")).map { it.toInt(16).toByte() }.toByteArray()
    private fun ByteArray.toHex() = joinToString(" ") { (it.toInt() and 0xFF).toString(16).uppercase().padStart(2, '0') }
    private fun tree(bytes: ByteArray): SnowedValue = f.decodeFromByteArray<SnowedValue>(bytes)
    private fun tree(s: String): SnowedValue = tree(hex(s))

    private val z7 = "00 00 00 00 00 00 00"
    private val uuidHex = "00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F"
    private val uuid = SnowedUuid(ByteArray(16) { it.toByte() })
    private val blobs = Blobs(byteArrayOf(1, 2), "hi", SnowedDecimal("1.5"), uuid)

    // The Blobs record in each form, without a header.
    private val blobs04 = "80 01 62 90 02 01 02 01 73 91 02 68 69 01 64 92 03 31 2E 35 01 75 93 10 $uuidHex 00"
    private val blobs03 = "80 01 62 10 02 $z7 01 02 01 73 11 02 $z7 68 69 01 64 12 03 $z7 31 2E 35 01 75 13 10 $z7 $uuidHex 00"

    // ── Two Binary-family forms ───────────────────────────────────────────────

    @Test fun bothFormsDecodeIdentically() {
        val pairs = listOf(
            "90 02 01 02" to "10 02 $z7 01 02",
            "91 02 68 69" to "11 02 $z7 68 69",
            "92 03 31 2E 35" to "12 03 $z7 31 2E 35",
            "93 10 $uuidHex" to "13 10 $z7 $uuidHex",
            "95 01 07" to "14 01 $z7 07",
            "AF 00" to "3F 00 $z7",
        )
        for ((varuint, fixed) in pairs) assertEquals(tree(varuint), tree(fixed), fixed)
        assertEquals(SnowedValue.Binary(byteArrayOf(1, 2)), tree("10 02 $z7 01 02"))
        assertEquals(SnowedValue.Str("hi"), tree("11 02 $z7 68 69"))
        assertEquals(SnowedValue.Decimal("1.5"), tree("12 03 $z7 31 2E 35"))
        assertEquals(SnowedValue.Uuid(uuid), tree("13 10 $z7 $uuidHex"))
    }

    @Test fun formsMixInOneDocument() {
        val mixed = tree("FE 01 40 91 02 68 69 11 02 $z7 68 69 90 00 10 00 $z7 FF")
        assertEquals(
            SnowedValue.Array(listOf(SnowedValue.Str("hi"), SnowedValue.Str("hi"), SnowedValue.Binary(ByteArray(0)), SnowedValue.Binary(ByteArray(0)))),
            mixed,
        )
        // A record whose fields alternate between the forms.
        val half = "80 01 62 10 02 $z7 01 02 01 73 91 02 68 69 01 64 12 03 $z7 31 2E 35 01 75 93 10 $uuidHex 00"
        assertEquals(blobs, f.decodeFromByteArray<Blobs>(hex(half)))
    }

    @Test fun typedDecodersAcceptEitherForm() {
        assertEquals(blobs, f.decodeFromByteArray<Blobs>(hex(blobs04)))
        assertEquals(blobs, f.decodeFromByteArray<Blobs>(hex(blobs03)))
        assertEquals(blobs, f.decodeFromByteArray<Blobs>(hex("FE 01 $blobs03")))
        assertEquals("hi", f.decodeFromByteArray<String>(hex("11 02 $z7 68 69")))
        assertContentEquals(byteArrayOf(1, 2), f.decodeFromByteArray<ByteArray>(hex("10 02 $z7 01 02")))
        assertEquals(uuid, f.decodeFromByteArray<SnowedUuid>(hex("13 10 $z7 $uuidHex")))
        assertEquals(uuid.toKotlinUuid(), f.decodeFromByteArray<kotlin.uuid.Uuid>(hex("13 10 $z7 $uuidHex")))
        // Every target's output decodes with every format.
        for (enc in listOf(f, v03, noHeader)) for (dec in listOf(f, v03, noHeader))
            assertEquals(blobs, dec.decodeFromByteArray<Blobs>(enc.encodeToByteArray(blobs)))
    }

    // ── Encoding targets ──────────────────────────────────────────────────────

    @Test fun defaultTargetWritesHeaderAndVaruintForm() {
        assertEquals(EncodingTarget.V0_4, SnowedConfiguration.Default.target)
        assertEquals(true, SnowedConfiguration.Default.writeDocumentHeader)
        assertEquals("FE 01 $blobs04", f.encodeToByteArray(blobs).toHex())
        assertEquals("FE 01 00", f.encodeToByteArray<String?>(null).toHex())
        assertEquals("FE 01 91 02 68 69", f.encodeToByteArray("hi").toHex())
        assertEquals("FE 01 90 00", f.encodeToByteArray(ByteArray(0)).toHex())
    }

    @Test fun target03WritesFixedLengthsAndNoHeader() {
        assertEquals(blobs03, v03.encodeToByteArray(blobs).toHex())
        assertEquals("11 02 $z7 68 69", v03.encodeToByteArray("hi").toHex())
        assertEquals("10 00 $z7", v03.encodeToByteArray(ByteArray(0)).toHex())
        assertEquals("12 01 $z7 30", v03.encodeToByteArray<SnowedValue>(SnowedValue.Decimal("0")).toHex())
        // Large lengths are 8 little-endian bytes.
        val big = v03.encodeToByteArray(ByteArray(300))
        assertEquals("10 2C 01 00 00 00 00 00 00", big.copyOf(9).toHex())
        // Other types are unchanged.
        assertEquals("04 2A 00 00 00 00 00 00 00", v03.encodeToByteArray(42L).toHex())
        assertEquals("41 FF", v03.encodeToByteArray(emptyMap<String, Int>()).toHex())
        // Asking for a header changes nothing: 0.3 never has one.
        val v03Header = SnowedFormat { target = EncodingTarget.V0_3; writeDocumentHeader = true }
        assertEquals(blobs03, v03Header.encodeToByteArray(blobs).toHex())
        assertNull(SnowedFormat.documentRevision(v03.encodeToByteArray(blobs)))
    }

    @Test fun headerCanBeSuppressed() {
        assertEquals(blobs04, noHeader.encodeToByteArray(blobs).toHex())
        assertEquals("00", noHeader.encodeToByteArray<String?>(null).toHex())
        assertNull(SnowedFormat.documentRevision(noHeader.encodeToByteArray(blobs)))
        assertEquals(1uL, SnowedFormat.documentRevision(f.encodeToByteArray(blobs)))
    }

    @Test fun encodingTargetFromString() {
        assertEquals(EncodingTarget.V0_3, EncodingTarget.of("0.3"))
        assertEquals(EncodingTarget.V0_4, EncodingTarget.of("0.4"))
        assertEquals("0.4", EncodingTarget.V0_4.version)
        for (bad in listOf("0.5", "0.2", "", "0.4.0", "v0.4", "0.30", "1"))
            assertFailsWith<IllegalArgumentException>(bad) { EncodingTarget.of(bad) }
        // Through the builder, the error comes when the option is set, not at encode time.
        assertFailsWith<IllegalArgumentException> { SnowedFormat { target = EncodingTarget.of("0.5") } }
    }

    @Test fun encodeToSnowedValueIgnoresTheWireForm() {
        assertEquals(f.encodeToSnowedValue(blobs), v03.encodeToSnowedValue(blobs))
        assertEquals(f.encodeToSnowedValue(blobs), noHeader.encodeToSnowedValue(blobs))
    }

    // ── One header per document ───────────────────────────────────────────────

    @Test fun nestedAndCustomEncodePathsWriteNoSecondHeader() {
        val holder = Holder(
            listOf(blobs),
            SnowedValue.Array(listOf(SnowedValue.Str("hi"), SnowedValue.Uuid(uuid))),
        )
        val body = "80 05 69 74 65 6D 73 40 $blobs04 FF 04 74 72 65 65 40 91 02 68 69 93 10 $uuidHex FF 00"
        assertEquals("FE 01 $body", f.encodeToByteArray(holder).toHex())
        assertEquals(holder, f.decodeFromByteArray<Holder>(f.encodeToByteArray(holder)))
        // A SnowedValue root, and a polymorphic/special-type root, also get exactly one.
        assertEquals("FE 01 93 10 $uuidHex", f.encodeToByteArray(uuid).toHex())
        assertEquals("FE 01 40 91 02 68 69 FF", f.encodeToByteArray<SnowedValue>(SnowedValue.Array(listOf(SnowedValue.Str("hi")))).toHex())
        // Pre-encoded Snowed bytes embedded as a ByteArray are an opaque Binary payload, not a header.
        val inner = f.encodeToByteArray(42L)
        val outer = f.encodeToByteArray(inner)
        assertEquals("FE 01 90 0B FE 01 04 2A 00 00 00 00 00 00 00", outer.toHex())
        assertContentEquals(inner, f.decodeFromByteArray<ByteArray>(outer))
    }

    @Test fun headerIsWrittenOnlyBeforeTheRootValue() {
        val w = SnowedWriter()
        w.writeNull()
        assertFailsWith<IllegalStateException> { w.writeDocumentHeader() }
        val w2 = SnowedWriter()
        w2.writeDocumentHeader()
        assertFailsWith<IllegalStateException> { w2.writeDocumentHeader() }
    }

    // ── Document Header decoding ──────────────────────────────────────────────

    @Test fun headerWithAnyRevisionIsAccepted() {
        for ((rev, header) in listOf(0uL to "FE 00", 1uL to "FE 01", 2uL to "FE 02", 127uL to "FE 7F", 128uL to "FE 80 01",
            ULong.MAX_VALUE to "FE FF FF FF FF FF FF FF FF FF 01")) {
            assertEquals(SnowedValue.Int64(42), tree("$header 04 2A 00 00 00 00 00 00 00"), header)
            assertEquals(blobs, f.decodeFromByteArray<Blobs>(hex("$header $blobs03")), header)
            assertEquals(rev, SnowedFormat.documentRevision(hex("$header 00")), header)
            val reader = SnowedReader(hex("$header 00"))
            assertEquals(SnowedValue.Null, reader.readRoot())
            assertEquals(rev, reader.revision, header)
        }
        val plain = SnowedReader(hex("00"))
        plain.readRoot()
        assertNull(plain.revision)
        assertNull(SnowedFormat.documentRevision(ByteArray(0)))
    }

    @Test fun malformedHeadersAreErrors() {
        for (bad in listOf(
            "FE",                // no revision
            "FE 01",             // no root value
            "FE 80 01",          // no root value
            "FE 80",             // truncated revision
            "FE 81 00 00",       // non-minimal revision
            "FE 80 80 80 80 80 80 80 80 80 80 01 00", // more than 10 bytes
            "FE FF FF FF FF FF FF FF FF FF 02 00", // above 2⁶⁴ − 1
            "FE 01 FE 01 00",    // a second header
            "FE 01 FE",
            "FE 01 00 00",       // trailing bytes still an error
        )) assertFailsWith<SnowedDecodeException>(bad) { tree(bad) }
        assertFailsWith<SnowedDecodeException> { SnowedFormat.documentRevision(hex("FE 81 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Long>(hex("FE 01")) }
    }

    @Test fun headerMarkerIsAnErrorWhereverAValueIsNested() {
        for (bad in listOf(
            "40 FE 01 00 FF",                 // Array element
            "80 01 78 FE 01 00 00",           // Object value
            "41 FE 01 00 FF",                 // Key-Value Array element
            "41 80 01 6B FE 01 00 01 76 00 00 FF", // pair key
            "41 80 01 6B 00 01 76 FE 01 00 00 FF", // pair value
            "FE 01 40 FE 01 00 FF",           // after a valid header, nested
        )) assertFailsWith<SnowedDecodeException>(bad) { tree(bad) }
    }

    // ── Reserved and Vector-only bytes ────────────────────────────────────────

    private val invalidValueBytes = (0xB0..0xFD).toList()

    @Test fun reservedAndVectorElementBytesAreErrorsEverywhere() {
        for (b in invalidValueBytes) {
            val t = b.toString(16).uppercase()
            for (bad in listOf(
                t, "$t 00", "FE 01 $t", "40 $t FF", "80 01 78 $t 00", "41 $t FF",
                "41 80 01 6B $t 01 76 00 00 FF", "41 80 01 6B 00 01 76 $t 00 FF",
            )) assertFailsWith<SnowedDecodeException>("$bad") { tree(bad) }
        }
    }

    @Test fun typedDecoderSkippingAnUnknownFieldStillRejectsReservedBytes() {
        val lenient = SnowedFormat { unknownKeys = UnknownKeyHandling.Ignore }
        assertEquals(OnlyN(1), lenient.decodeFromByteArray<OnlyN>(hex("80 01 6E 04 01 $z7 01 78 91 00 00")))
        for (t in listOf("B0", "C0", "DF", "E0", "EF", "F0", "FD", "FE")) {
            // Directly in the unknown field, and nested inside it.
            for (field in listOf(t, "40 $t FF", "80 01 79 $t 00")) {
                val bytes = hex("80 01 6E 04 01 $z7 01 78 $field 00")
                assertFailsWith<SnowedDecodeException>("$t in $field") { lenient.decodeFromByteArray<OnlyN>(bytes) }
            }
        }
    }

    @Test fun highKeyLengthsAreStillKeyLengths() {
        for (len in listOf(0x90, 0xAF, 0xB0, 0xC0, 0xE0, 0xFE, 0xFF)) {
            val key = "k".repeat(len)
            val l = len.toString(16).uppercase()
            val bytes = hex("80 $l " + key.encodeToByteArray().toHex() + " 03 00")
            assertEquals(SnowedValue.Object(mapOf(key to SnowedValue.Bool(true))), tree(bytes), l)
            assertEquals("FE 01 " + bytes.toHex(), f.encodeToByteArray<SnowedValue>(tree(bytes)).toHex())
        }
    }

    @Test fun roundingDownCoversEveryByteBelow0xB0() {
        for (b in 0x00..0xAF) {
            val base = SnowedReader.baseType(b)
            if (base == SnowedReader.NO_BASE_TYPE) fail("0x${b.toString(16)} has no base type")
        }
        assertEquals(0x80, SnowedReader.baseType(0x8F))
        assertEquals(0x90, SnowedReader.baseType(0x90))
        assertEquals(0x90, SnowedReader.baseType(0xAF))
        assertEquals(0x10, SnowedReader.baseType(0x3F))
        for (b in invalidValueBytes + 0xFE) assertEquals(SnowedReader.NO_BASE_TYPE, SnowedReader.baseType(b))
    }
}
