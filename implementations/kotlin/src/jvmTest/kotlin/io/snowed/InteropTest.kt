package io.snowed

import kotlinx.serialization.Contextual
import kotlinx.serialization.MissingFieldException
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import java.io.ByteArrayInputStream
import java.io.SequenceInputStream
import java.math.BigDecimal
import java.time.Instant
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

// Regression tests for the interop review (numbers refer to the findings in ISSUES.md).

@Serializable private data class WithLong(val n: Long)
@Serializable private data class WithInt(val n: Int)
@Serializable private data class WithULong(val n: ULong)
@Serializable private data class WithUnsigned(val a: UByte, val b: UShort, val c: UInt, val d: ULong)
@Serializable private data class WithBytes(val b: ByteArray) {
    override fun equals(other: Any?) = other is WithBytes && b.contentEquals(other.b)
    override fun hashCode() = b.contentHashCode()
}
@Serializable private data class WithNullableBytes(val b: ByteArray? = null)
@Serializable private data class WithNullableStr(val s: String?)
@Serializable private data class WithNullableDefault(val s: String? = "fallback")
@Serializable private data class WithNullableSpecials(
    val id: SnowedUuid? = null,
    val d: SnowedDateTime? = null,
    val dec: SnowedDecimal? = null,
    val v: SnowedValue? = null,
)
@Serializable private data class WithDefault(val name: String, val enabled: Boolean = true)
@Serializable private data class WithBoolList(val flags: List<Boolean?>)
@Serializable private data class WithUuid(val id: SnowedUuid)
@Serializable private data class WithDouble(val d: Double)
@Serializable private data class WithString(val s: String)
@Serializable private enum class RColor { Red, Green }
@Serializable private data class WithEnum(val c: RColor = RColor.Red)
@Serializable private data class WithEnumMap(val m: Map<RColor, Int>)
@Serializable private data class WithIntMap(val m: Map<Int, String>)
@Serializable private data class WithULongMap(val m: Map<ULong, String>)
@Serializable private sealed class RShape
@Serializable @SerialName("circle") private data class RCircle(val radius: Double) : RShape()
@Serializable @SerialName("square") private data class RSquare(val side: Double) : RShape()
@Serializable @SerialName("origin") private object ROrigin : RShape()
@Serializable private data class Drawing(val shapes: List<RShape>, val main: RShape? = null)
@Serializable @SerialName("clash") private data class RClash(val type: String) : RShape()
@Serializable private data class RNamed(@SerialName("UserID") val userId: String, @SnowedName("HTTPCode") val httpCode: Int)
@Serializable private data class RValidated(val n: Int) { init { require(n >= 0) { "n must be non-negative" } } }
@Serializable private data class RJvm(@Contextual val id: UUID, @Contextual val price: BigDecimal, @Contextual val at: Instant)

class InteropTest {
    private val f = SnowedFormat()

    private fun obj(vararg pairs: Pair<String, SnowedValue>): ByteArray =
        f.encodeToByteArray<SnowedValue>(SnowedValue.Object(linkedMapOf(*pairs)))

    private fun hex(s: String): ByteArray =
        s.trim().split(Regex("\\s+")).map { it.toInt(16).toByte() }.toByteArray()

    private fun tree(bytes: ByteArray): SnowedValue = f.decodeFromByteArray<SnowedValue>(bytes)

    // ── 1, 9: integers ────────────────────────────────────────────────────────

    @Test fun uint64DecodesIntoSignedFields() {
        val u = obj("n" to SnowedValue.UInt64(5uL))
        assertEquals(WithLong(5), f.decodeFromByteArray(u))
        assertEquals(WithInt(5), f.decodeFromByteArray(u))
        assertEquals(WithULong(5uL), f.decodeFromByteArray(u))
    }

    @Test fun integralFloatDecodesIntoInt() {
        assertEquals(WithInt(3), f.decodeFromByteArray(obj("n" to SnowedValue.Float64(3.0))))
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(obj("n" to SnowedValue.Float64(3.5))) }
    }

    @Test fun narrowingOverflowThrows() {
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(obj("n" to SnowedValue.Int64(4294967297L))) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithLong>(obj("n" to SnowedValue.UInt64(ULong.MAX_VALUE))) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithULong>(obj("n" to SnowedValue.Int64(-1))) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Byte>(f.encodeToByteArray(200L)) }
    }

    // ── 2: unsigned values are written as UInt64 ──────────────────────────────

    @Test fun unsignedEncodesAsUInt64() {
        assertEquals("FE 01 05 FF FF FF FF FF FF FF FF", f.encodeToByteArray(ULong.MAX_VALUE).toHex())
        assertEquals("FE 01 05 07 00 00 00 00 00 00 00", f.encodeToByteArray(7u).toHex())
        val v = WithUnsigned(UByte.MAX_VALUE, UShort.MAX_VALUE, UInt.MAX_VALUE, ULong.MAX_VALUE)
        val t = tree(f.encodeToByteArray(v)) as SnowedValue.Object
        assertEquals(SnowedValue.UInt64(255uL), t.entries["a"])
        assertEquals(SnowedValue.UInt64(65535uL), t.entries["b"])
        assertEquals(SnowedValue.UInt64(4294967295uL), t.entries["c"])
        assertEquals(SnowedValue.UInt64(ULong.MAX_VALUE), t.entries["d"])
        assertEquals(v, f.decodeFromByteArray(f.encodeToByteArray(v)))
    }

    @Test fun unsignedRangeChecked() {
        @Serializable data class B(val b: UByte)
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<B>(obj("b" to SnowedValue.UInt64(256uL))) }
        assertEquals(B(255u), f.decodeFromByteArray(obj("b" to SnowedValue.Int64(255))))
    }

    // ── 3: ByteArray is Binary ────────────────────────────────────────────────

    @Test fun byteArrayIsBinary() {
        assertEquals("FE 01 80 01 62 90 02 01 02 00", f.encodeToByteArray(WithBytes(byteArrayOf(1, 2))).toHex())
        assertEquals(WithBytes(byteArrayOf(1, 2)), f.decodeFromByteArray(obj("b" to SnowedValue.Binary(byteArrayOf(1, 2)))))
        assertContentEquals(byteArrayOf(9), f.decodeFromByteArray<ByteArray>(f.encodeToByteArray(byteArrayOf(9))))
        assertContentEquals(byteArrayOf(3), f.decodeFromByteArray<List<ByteArray>>(f.encodeToByteArray(listOf(byteArrayOf(3))))[0])
        assertNull(f.decodeFromByteArray<WithNullableBytes>(f.encodeToByteArray(WithNullableBytes())).b)
        assertContentEquals(byteArrayOf(4), f.decodeFromByteArray<WithNullableBytes>(f.encodeToByteArray(WithNullableBytes(byteArrayOf(4)))).b)
    }

    // ── 4: nullable special types ─────────────────────────────────────────────

    @Test fun nullableSpecialTypesDecodeWhenPresent() {
        val uuid = SnowedUuid(ByteArray(16) { it.toByte() })
        val v = WithNullableSpecials(uuid, SnowedDateTime(1.0), SnowedDecimal("2.5"), SnowedValue.Int64(1))
        assertEquals(v, f.decodeFromByteArray(f.encodeToByteArray(v)))
        assertEquals(WithNullableSpecials(), f.decodeFromByteArray(f.encodeToByteArray(WithNullableSpecials())))
        assertEquals(listOf(uuid, null), f.decodeFromByteArray<List<SnowedUuid?>>(f.encodeToByteArray(listOf(uuid, null))))
    }

    // ── 5: absent nullable property ───────────────────────────────────────────

    @Test fun missingNullableIsNull() {
        assertEquals(WithNullableStr(null), f.decodeFromByteArray(hex("80 00")))
        assertEquals(WithNullableDefault("fallback"), f.decodeFromByteArray(hex("80 00")))
        @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
        assertFailsWith<MissingFieldException> { f.decodeFromByteArray<WithString>(hex("80 00")) }
    }

    // ── 6: defaults are written ───────────────────────────────────────────────

    @Test fun defaultsEncodedByDefault() {
        val t = tree(f.encodeToByteArray(WithDefault("a"))) as SnowedValue.Object
        assertEquals(SnowedValue.Bool(true), t.entries["enabled"])
    }

    @Test fun explicitNullsFalseOmitsNulls() {
        val g = SnowedFormat { explicitNulls = false }
        assertEquals("FE 01 80 00", g.encodeToByteArray(WithNullableStr(null)).toHex())
        assertEquals(WithNullableStr(null), g.decodeFromByteArray(g.encodeToByteArray(WithNullableStr(null))))
    }

    // ── 7: Boolean? everywhere ────────────────────────────────────────────────

    @Test fun nullableBooleans() {
        val v = WithBoolList(listOf(true, false, null))
        assertEquals(v, f.decodeFromByteArray(f.encodeToByteArray(v)))
        assertEquals(true, f.decodeFromByteArray<Boolean?>(f.encodeToByteArray<Boolean?>(true)))
        assertEquals(false, f.decodeFromByteArray<Boolean?>(f.encodeToByteArray<Boolean?>(false)))
        assertNull(f.decodeFromByteArray<Boolean?>(f.encodeToByteArray<Boolean?>(null)))
    }

    // ── 8: polymorphism and coerceInputValues ─────────────────────────────────

    @Test fun polymorphismIsFlat() {
        val t = tree(f.encodeToByteArray<RShape>(RCircle(2.5)))
        assertEquals(
            SnowedValue.Object(mapOf("type" to SnowedValue.Str("circle"), "radius" to SnowedValue.Float64(2.5))), t)
        val bytes = obj("radius" to SnowedValue.Float64(2.5), "type" to SnowedValue.Str("circle"))
        assertEquals(RCircle(2.5), f.decodeFromByteArray<RShape>(bytes))
    }

    @Test fun polymorphismNestedAndObjects() {
        val d = Drawing(listOf(RCircle(1.0), RSquare(2.0), ROrigin), main = ROrigin)
        assertEquals(d, f.decodeFromByteArray(f.encodeToByteArray(d)))
        val strict = SnowedFormat { unknownKeys = UnknownKeyHandling.Error }
        assertEquals(d, strict.decodeFromByteArray(strict.encodeToByteArray(d)))
    }

    @Test fun customClassDiscriminator() {
        val g = SnowedFormat { classDiscriminator = "kind" }
        val t = tree(g.encodeToByteArray<RShape>(RSquare(1.0))) as SnowedValue.Object
        assertEquals(SnowedValue.Str("square"), t.entries["kind"])
        assertEquals(RSquare(1.0), g.decodeFromByteArray<RShape>(g.encodeToByteArray<RShape>(RSquare(1.0))))
    }

    @Test fun polymorphismErrors() {
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<RShape>(obj("radius" to SnowedValue.Float64(1.0))) }
        assertFailsWith<SerializationException> { f.decodeFromByteArray<RShape>(obj("type" to SnowedValue.Str("hexagon"))) }
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray<RShape>(RClash("x")) }
    }

    @Test fun coerceInputValues() {
        val g = SnowedFormat { coerceInputValues = true }
        val nullEnabled = obj("name" to SnowedValue.Str("a"), "enabled" to SnowedValue.Null)
        assertEquals(WithDefault("a", true), g.decodeFromByteArray(nullEnabled))
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithDefault>(nullEnabled) }
        assertEquals(WithEnum(RColor.Red), g.decodeFromByteArray(obj("c" to SnowedValue.Str("Purple"))))
    }

    // ── 10: empty keys ────────────────────────────────────────────────────────

    @Test fun emptyKeyRejected() {
        // Object (record) keys: 1–255 bytes.
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf("" to SnowedValue.Null))) }
        assertFailsWith<SnowedEncodeException> {
            f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf("x".repeat(256) to SnowedValue.Null)))
        }
        f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf("x".repeat(255) to SnowedValue.Null)))
        // Map keys are values (0x41): an empty or 300-byte String key is fine.
        val m = mapOf("" to 1, "x".repeat(300) to 2)
        assertEquals(m, f.decodeFromByteArray<Map<String, Int>>(f.encodeToByteArray(m)))
    }

    // ── 11: map keys ──────────────────────────────────────────────────────────

    @Test fun mapsAreKeyValueArrays() {
        // Keys keep their type (§5.11.1): Int key 1 is Int64 1, not "1".
        val i = WithIntMap(mapOf(1 to "a", -5 to "b"))
        assertEquals(i, f.decodeFromByteArray(f.encodeToByteArray(i)))
        assertEquals(
            SnowedValue.KeyValueArray(listOf(
                SnowedValue.Int64(1) to SnowedValue.Str("a"), SnowedValue.Int64(-5) to SnowedValue.Str("b"))),
            (tree(f.encodeToByteArray(i)) as SnowedValue.Object).entries["m"],
        )
        assertEquals("FE 01 41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 03 00 FF",
            f.encodeToByteArray(mapOf(1L to true)).toHex())
        // String keys too, and the empty map.
        assertEquals("FE 01 41 FF", f.encodeToByteArray(emptyMap<String, Int>()).toHex())
        assertIs<SnowedValue.KeyValueArray>(tree(f.encodeToByteArray(mapOf("a" to 1))))
        // Any key type round-trips.
        val e = WithEnumMap(mapOf(RColor.Red to 1, RColor.Green to 2))
        assertEquals(e, f.decodeFromByteArray(f.encodeToByteArray(e)))
        val u = WithULongMap(mapOf(ULong.MAX_VALUE to "max"))
        assertEquals(u, f.decodeFromByteArray(f.encodeToByteArray(u)))
        val d = mapOf(1.5 to 1, -0.0 to 2)
        assertEquals(d, f.decodeFromByteArray<Map<Double, Int>>(f.encodeToByteArray(d)))
        val uuidKey = mapOf(SnowedUuid(ByteArray(16) { it.toByte() }) to "u")
        assertEquals(uuidKey, f.decodeFromByteArray<Map<SnowedUuid, String>>(f.encodeToByteArray(uuidKey)))
        val pointKey = mapOf(Point(1, 2) to "p")
        assertEquals(pointKey, f.decodeFromByteArray<Map<Point, String>>(f.encodeToByteArray(pointKey)))
    }

    @Test fun mapsReadObjectsToo() {
        // Data written as an Object (e.g. by Python, or before 0x41) reads into a map.
        val bytes = obj("m" to SnowedValue.Object(mapOf("Red" to SnowedValue.Int64(1))))
        assertEquals(WithEnumMap(mapOf(RColor.Red to 1)), f.decodeFromByteArray(bytes))
        assertEquals(mapOf("a" to 1), f.decodeFromByteArray<Map<String, Int>>(obj("a" to SnowedValue.Int64(1))))
        assertEquals(emptyMap(), f.decodeFromByteArray<Map<Int, Int>>(hex("80 00")))
        // A non-empty Object can't become Int keys: "1" is a String.
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<Map<Int, String>>(obj("1" to SnowedValue.Str("a")))
        }
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<WithEnumMap>(obj("m" to SnowedValue.Object(mapOf("Blue" to SnowedValue.Int64(1)))))
        }
    }

    @Test fun recordsReadStringKeyedKeyValueArrays() {
        fun kv(vararg pairs: Pair<String, SnowedValue>) = f.encodeToByteArray<SnowedValue>(
            SnowedValue.KeyValueArray(pairs.map { SnowedValue.Str(it.first) to it.second }))
        assertEquals(WithDefault("a", false),
            f.decodeFromByteArray(kv("name" to SnowedValue.Str("a"), "enabled" to SnowedValue.Bool(false))))
        // Keys are NFC-normalized to match field names, and NFC collisions are errors.
        @Serializable data class Cafe(val café: Int)
        assertEquals(Cafe(1), f.decodeFromByteArray(kv("cafe\u0301" to SnowedValue.Int64(1))))
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<Cafe>(kv("caf\u00e9" to SnowedValue.Int64(1), "cafe\u0301" to SnowedValue.Int64(2)))
        }
        // A non-String key can't name a field.
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<WithInt>(f.encodeToByteArray<SnowedValue>(
                SnowedValue.KeyValueArray(listOf(SnowedValue.Int64(1) to SnowedValue.Int64(2)))))
        }
        // Polymorphic records too.
        assertEquals(RCircle(2.5), f.decodeFromByteArray<RShape>(
            kv("type" to SnowedValue.Str("circle"), "radius" to SnowedValue.Float64(2.5))))
    }

    @Test fun keysEqualInKotlinButDifferentOnTheWireFail() {
        // Int64 1 and UInt64 1 are different wire keys but the same Long.
        val bytes = f.encodeToByteArray<SnowedValue>(SnowedValue.KeyValueArray(listOf(
            SnowedValue.Int64(1) to SnowedValue.Str("a"), SnowedValue.UInt64(1u) to SnowedValue.Str("b"))))
        assertEquals(2, (f.decodeFromByteArray<SnowedValue>(bytes) as SnowedValue.KeyValueArray).pairs.size)
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Map<Long, String>>(bytes) }
    }

    // ── 12, 24: consistent coercion at every level ────────────────────────────

    @Test fun doubleAcceptsNumbersEverywhere() {
        assertEquals(WithDouble(1.0), f.decodeFromByteArray(obj("d" to SnowedValue.Int64(1))))
        assertEquals(1.0, f.decodeFromByteArray<Double>(f.encodeToByteArray(1L)))
        assertEquals(listOf(1.0, 2.0), f.decodeFromByteArray<List<Double>>(f.encodeToByteArray(listOf(1L, 2L))))
        assertEquals(3.0, f.decodeFromByteArray<Double>(f.encodeToByteArray(3uL)))
        val dt = f.encodeToByteArray<SnowedValue>(SnowedValue.DateTime(1.0))
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Double>(dt) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithDouble>(obj("d" to SnowedValue.DateTime(1.0))) }
    }

    @Test fun stringRequiresString() {
        val bin = f.encodeToByteArray<SnowedValue>(SnowedValue.Binary("hi".encodeToByteArray()))
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<String>(bin) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<List<String>>(hex("40") + bin + hex("FF")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithString>(obj("s" to SnowedValue.Binary(byteArrayOf()))) }
    }

    // ── 13: naming strategy ───────────────────────────────────────────────────

    @Test fun snakeCaseAcronymsAndSnowedName() {
        val g = SnowedFormat { namingStrategy = SnowedNamingStrategy.SnakeCase }
        val t = tree(g.encodeToByteArray(RNamed("x", 200))) as SnowedValue.Object
        // @SerialName feeds the strategy (kotlinx can't tell it apart); @SnowedName is verbatim.
        assertEquals(setOf("user_id", "HTTPCode"), t.entries.keys)
        assertEquals(RNamed("x", 200), g.decodeFromByteArray(g.encodeToByteArray(RNamed("x", 200))))
        assertEquals("http_server_url", "HTTPServerURL".applyNamingStrategy(SnowedNamingStrategy.SnakeCase))
        assertEquals("first_name", "firstName".applyNamingStrategy(SnowedNamingStrategy.SnakeCase))
    }

    // ── 14: duplicate keys in SnowedValue ─────────────────────────────────────

    @Test fun duplicateKeysAppliedToSnowedValue() {
        val b = hex("80 01 61 00 01 61 02 00")
        assertFailsWith<SnowedDecodeException> {
            SnowedFormat { duplicateKeys = DuplicateKeyHandling.Error }.decodeFromByteArray<SnowedValue>(b)
        }
        assertEquals(SnowedValue.Object(mapOf("a" to SnowedValue.Null)),
            SnowedFormat { duplicateKeys = DuplicateKeyHandling.FirstWins }.decodeFromByteArray<SnowedValue>(b))
        assertEquals(SnowedValue.Object(mapOf("a" to SnowedValue.Bool(false))), f.decodeFromByteArray<SnowedValue>(b))
    }

    // ── 15: lone surrogates ───────────────────────────────────────────────────

    @Test fun loneSurrogateRejected() {
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray("a\uD800b") }
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray('\uD83D') }
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray(mapOf("\uDC00" to 1)) }
        assertEquals("a😀b", f.decodeFromByteArray<String>(f.encodeToByteArray("a😀b")))
    }

    // ── 16: decimals ──────────────────────────────────────────────────────────

    @Test fun decimalsValidatedAndCanonical() {
        for (bad in listOf("abc", "", "1e5", "+1", ".5", "5.", "1.2.3", "--1", "0x10")) {
            val b = byteArrayOf(0x92.toByte()) + Varuint.encode(bad.length.toULong()) + bad.encodeToByteArray()
            assertFailsWith<SnowedDecodeException>(bad) { f.decodeFromByteArray<SnowedValue>(b) }
            // The fixed-length form is validated the same way.
            val fixed = byteArrayOf(0x12, bad.length.toByte(), 0, 0, 0, 0, 0, 0, 0) + bad.encodeToByteArray()
            assertFailsWith<SnowedDecodeException>(bad) { f.decodeFromByteArray<SnowedValue>(fixed) }
            assertFailsWith<IllegalArgumentException>(bad) { SnowedDecimal.parse(bad) }
        }
        // Valid but not canonical on the wire: accepted and canonicalized.
        val b = byteArrayOf(0x92.toByte()) + Varuint.encode(7uL) + "-001.50".encodeToByteArray()
        assertEquals(SnowedDecimal("-1.5"), f.decodeFromByteArray<SnowedDecimal>(b))
        assertEquals("0", SnowedDecimal.parse("-0.000").value)
        assertEquals("100", SnowedDecimal.parse("0100").value)
        assertFailsWith<IllegalArgumentException> { SnowedDecimal("1.50") }
        assertFailsWith<IllegalArgumentException> { SnowedValue.Decimal("abc") }
    }

    // ── 18: length overflow ───────────────────────────────────────────────────

    @Test fun lengthNearIntMaxIsDecodeError() {
        // Int.MAX_VALUE (FF FF FF FF 07) and just below it: more than the input holds.
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("90 FF FF FF FF 07")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<String>(hex("91 FF FF FF FF 07")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<ByteArray>(hex("90 F7 FF FF FF 07 00")) }
        // Int.MAX_VALUE + 1 and ULong.MAX_VALUE: above the platform maximum.
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("90 80 80 80 80 08")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("90 FF FF FF FF FF FF FF FF FF 01")) }
        // The same in the fixed-length form (§5.7.1).
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("10 FF FF FF 7F 00 00 00 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<String>(hex("11 FF FF FF 7F 00 00 00 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("10 00 00 00 80 00 00 00 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(hex("10 FF FF FF FF FF FF FF FF")) }
    }

    // ── 19: every failure is a SerializationException ─────────────────────────

    @Test fun failuresAreSerializationExceptions() {
        val asSerialization: SerializationException = SnowedDecodeException("x") // compile-time check
        assertTrue(asSerialization.message == "x")
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(hex("80 01 FF 00 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Map<String, Int>>(hex("80 01 FF 00 00")) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(obj("n" to SnowedValue.Str("x"))) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(obj("n" to SnowedValue.Null)) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<WithInt>(f.encodeToByteArray(listOf(1))) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<RValidated>(obj("n" to SnowedValue.Int64(-1))) }
    }

    @Test fun errorMessagesIncludePath() {
        @Serializable data class Inner(val n: Int)
        @Serializable data class Outer(val items: List<Inner>)
        val bytes = obj("items" to SnowedValue.Array(listOf(
            SnowedValue.Object(mapOf("n" to SnowedValue.Int64(1))),
            SnowedValue.Object(mapOf("n" to SnowedValue.Str("two"))),
        )))
        val e = assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Outer>(bytes) }
        assertTrue("$.items[1].n" in e.message!!, e.message)
    }

    // ── 20, 25: depth ─────────────────────────────────────────────────────────

    @Test fun depthLimitCountsContainersOnly() {
        // 64 nested arrays holding a scalar decode; 65 nested arrays don't.
        val ok = ByteArray(64) { 0x40 } + hex("04 01 00 00 00 00 00 00 00") + ByteArray(64) { -1 }
        f.decodeFromByteArray<SnowedValue>(ok)
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(ByteArray(65) { 0x40 } + ByteArray(65) { -1 }) }
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<List<SnowedValue>>(ByteArray(100_000) { 0x40 } + ByteArray(100_000) { -1 })
        }
        assertFailsWith<IllegalArgumentException> { SnowedFormat { maxDepth = 0 } }
    }

    @Serializable private data class Node(val child: Node? = null, val n: Int = 0)

    private fun chain(containers: Int): Node { var n = Node(); repeat(containers - 1) { n = Node(n) }; return n }
    private fun nestedArrays(depth: Int): SnowedValue =
        (1 until depth).fold<Int, SnowedValue>(SnowedValue.Array(listOf(SnowedValue.Int64(1)))) { v, _ -> SnowedValue.Array(listOf(v)) }

    @Test fun encoderEnforcesDepthLimit() {
        // Typed: 64 nested objects encode and decode; 65 don't encode.
        assertEquals(chain(64), f.decodeFromByteArray<Node>(f.encodeToByteArray(chain(64))))
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray(chain(65)) }
        assertFailsWith<SnowedEncodeException> { f.encodeTo(java.io.ByteArrayOutputStream(), chain(65)) }
        // SnowedValue, and a SnowedValue nested inside a typed list: one shared count.
        f.encodeToByteArray<SnowedValue>(nestedArrays(64))
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray<SnowedValue>(nestedArrays(65)) }
        f.encodeToByteArray(listOf(nestedArrays(63)))
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray(listOf(nestedArrays(64))) }
        // A custom limit applies to both directions.
        val deep = SnowedFormat { maxDepth = 100 }
        assertEquals(chain(100), deep.decodeFromByteArray<Node>(deep.encodeToByteArray(chain(100))))
        assertFailsWith<SnowedEncodeException> { deep.encodeToByteArray(chain(101)) }
    }

    // ── 21: streams ───────────────────────────────────────────────────────────

    @Test fun decodeFromStreamReadsOneValue() {
        val stream = SequenceInputStream(
            ByteArrayInputStream(f.encodeToByteArray(WithInt(1)) + f.encodeToByteArray(WithInt(2))),
            ByteArrayInputStream(f.encodeToByteArray("tail")),
        )
        assertEquals(WithInt(1), f.decodeFrom<WithInt>(stream))
        assertEquals(WithInt(2), f.decodeFrom<WithInt>(stream))
        assertEquals("tail", f.decodeFrom<String>(stream))
        assertEquals(-1, stream.read())
    }

    @Test fun decodeFromStreamHugeLengthFailsWithoutAllocating() {
        assertFailsWith<SnowedDecodeException> {
            f.decodeFrom<SnowedValue>(ByteArrayInputStream(hex("10 FF FF FF 7F 00 00 00 00 01 02")))
        }
        assertFailsWith<SnowedDecodeException> {
            f.decodeFrom<SnowedValue>(ByteArrayInputStream(hex("FE 01 90 FF FF FF FF 07 01 02")))
        }
        assertFailsWith<SnowedDecodeException> { f.decodeFrom<SnowedValue>(ByteArrayInputStream(hex("40 00"))) }
    }

    // ── 22: SnowedUuid / Binary value semantics ───────────────────────────────

    @Test fun uuidValueSemantics() {
        val bytes = ByteArray(16) { it.toByte() }
        val a = WithUuid(SnowedUuid(bytes))
        assertEquals(a, f.decodeFromByteArray<WithUuid>(f.encodeToByteArray(a)))
        assertEquals("00010203-0405-0607-0809-0a0b0c0d0e0f", SnowedUuid(bytes).toString())
        assertEquals(SnowedUuid(bytes), SnowedUuid.parse("00010203-0405-0607-0809-0A0B0C0D0E0F"))
        assertEquals(SnowedUuid(bytes), SnowedUuid.parse("000102030405060708090a0b0c0d0e0f"))
        bytes[0] = 9
        assertEquals(0L, SnowedUuid(ByteArray(16)).mostSignificantBits) // no aliasing
        assertFailsWith<IllegalArgumentException> { SnowedUuid(ByteArray(15)) }
        assertFailsWith<IllegalArgumentException> { SnowedUuid.parse("nope") }
    }

    @Test fun binaryIsImmutable() {
        val src = byteArrayOf(1, 2, 3)
        val b = SnowedValue.Binary(src)
        src[0] = 9
        b.bytes[1] = 9
        assertContentEquals(byteArrayOf(1, 2, 3), b.bytes)
        assertEquals("Binary(size=3, 010203)", b.toString())
    }

    // ── 26: JVM type serializers ──────────────────────────────────────────────

    @Test fun jvmContextualSerializers() {
        val g = SnowedFormat { serializersModule = SnowedJvmModule }
        val v = RJvm(UUID.fromString("550e8400-e29b-41d4-a716-446655440000"), BigDecimal("12.50"), Instant.ofEpochMilli(1_700_000_000_123))
        val t = tree(g.encodeToByteArray(v)) as SnowedValue.Object
        assertEquals(SnowedValue.Uuid(SnowedUuid.parse("550e8400-e29b-41d4-a716-446655440000")), t.entries["id"])
        assertEquals(SnowedValue.Decimal("12.5"), t.entries["price"])
        assertEquals(SnowedValue.DateTime(1_700_000_000_123.0), t.entries["at"])
        assertEquals(v.copy(price = BigDecimal("12.5")), g.decodeFromByteArray(g.encodeToByteArray(v)))
    }

    @Test fun jvmSerializersFollowTheTarget() {
        val v = RJvm(UUID.fromString("550e8400-e29b-41d4-a716-446655440000"), BigDecimal("12.5"), Instant.ofEpochMilli(0))
        val g04 = SnowedFormat { serializersModule = SnowedJvmModule }
        val g03 = SnowedFormat { serializersModule = SnowedJvmModule; target = EncodingTarget.V0_3 }
        val b04 = g04.encodeToByteArray(v).toHex()
        val b03 = g03.encodeToByteArray(v).toHex()
        assertTrue(b04.startsWith("FE 01 80 02 69 64 93 10 55 0E"), b04)
        assertTrue("05 70 72 69 63 65 92 04 31 32 2E 35" in b04, b04)
        assertTrue(b03.startsWith("80 02 69 64 13 10 00 00 00 00 00 00 00 55 0E"), b03)
        assertTrue("05 70 72 69 63 65 12 04 00 00 00 00 00 00 00 31 32 2E 35" in b03, b03)
        assertEquals(v, g04.decodeFromByteArray(hex(b03)))
        assertEquals(v, g03.decodeFromByteArray(hex(b04)))
    }

    // ── helpers ───────────────────────────────────────────────────────────────

    private fun ByteArray.toHex() = joinToString(" ") { "%02X".format(it.toInt() and 0xFF) }
}
