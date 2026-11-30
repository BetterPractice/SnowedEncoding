package io.snowed

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.microseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Instant
import kotlin.uuid.Uuid

@Serializable private data class Event(val id: Uuid, val at: Instant, val seen: Instant? = null, val tags: Map<Uuid, Instant> = emptyMap())

/** A deliberate String form: a custom serializer is left alone. */
private object UuidAsString : KSerializer<Uuid> {
    override val descriptor = PrimitiveSerialDescriptor("test.UuidAsString", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Uuid) = encoder.encodeString(value.toString())
    override fun deserialize(decoder: Decoder) = Uuid.parse(decoder.decodeString())
}
@Serializable private data class Custom(@Serializable(with = UuidAsString::class) val id: Uuid)

/** kotlin.uuid.Uuid and kotlin.time.Instant use the native UUID (0x13) and DateTime (0x09) types. */
class StdlibTypesTest {
    private val f = SnowedFormat()
    private val uuid = Uuid.parse("550e8400-e29b-41d4-a716-446655440000")

    private fun ByteArray.toHex() = joinToString(" ") { "%02X".format(it.toInt() and 0xFF) }

    @Test fun uuidIsTheNativeType() {
        assertEquals(
            "13 10 00 00 00 00 00 00 00 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00",
            f.encodeToByteArray(uuid).toHex(),
        )
        assertContentEquals(f.encodeToByteArray(SnowedUuid.parse(uuid.toString())), f.encodeToByteArray(uuid))
        assertEquals(uuid, f.decodeFromByteArray<Uuid>(f.encodeToByteArray(uuid)))
        assertEquals(uuid, uuid.toSnowedUuid().toKotlinUuid())
    }

    @Test fun instantIsTheNativeType() {
        val at = Instant.fromEpochMilliseconds(1_000)
        assertEquals("09 00 00 00 00 00 40 8F 40", f.encodeToByteArray(at).toHex())
        assertEquals(at, f.decodeFromByteArray<Instant>(f.encodeToByteArray(at)))
        assertContentEquals(f.encodeToByteArray(SnowedDateTime(1000.0)), f.encodeToByteArray(at))
    }

    @Test fun instantPrecision() {
        // Whole milliseconds are exact.
        val ms = Instant.fromEpochMilliseconds(1_700_000_000_123)
        assertEquals(ms, f.decodeFromByteArray<Instant>(f.encodeToByteArray(ms)))
        // A present-day timestamp is ~1.7e12 ms, where Float64 values are 244 ns apart, so a
        // sub-millisecond fraction comes back within half of that.
        val us = ms + 456.microseconds
        val back = f.decodeFromByteArray<Instant>(f.encodeToByteArray(us))
        assertTrue((back - us).absoluteValue <= 122.nanoseconds, "off by ${back - us}")
        // Before the epoch, the fraction counts forward from the earlier millisecond.
        assertEquals(Instant.fromEpochMilliseconds(0) - 1_500_000.nanoseconds, SnowedDateTime(-1.5).toKotlinInstant())
    }

    @Test fun inFieldsNullablesAndMapKeys() {
        val e = Event(uuid, Instant.fromEpochMilliseconds(5), null, mapOf(uuid to Instant.fromEpochMilliseconds(6)))
        assertEquals(e, f.decodeFromByteArray(f.encodeToByteArray(e)))
        val tree = f.encodeToSnowedValue(e) as SnowedValue.Object
        assertEquals(SnowedValue.Uuid(uuid.toSnowedUuid()), tree.entries["id"])
        assertEquals(SnowedValue.DateTime(5.0), tree.entries["at"])
        assertEquals(SnowedValue.Null, tree.entries["seen"])
        assertNull(f.decodeFromByteArray<Event>(f.encodeToByteArray(e)).seen)
        assertEquals(listOf(uuid), f.decodeFromByteArray<List<Uuid>>(f.encodeToByteArray(listOf(uuid))))
    }

    @Test fun wrongWireTypeIsAnError() {
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Uuid>(f.encodeToByteArray(uuid.toString())) }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Instant>(f.encodeToByteArray(1000.0)) }
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<Instant>(f.encodeToByteArray<SnowedValue>(SnowedValue.DateTime(Double.NaN)))
        }
        assertFailsWith<SnowedDecodeException> {
            f.decodeFromByteArray<Instant>(f.encodeToByteArray<SnowedValue>(SnowedValue.DateTime(1e300)))
        }
    }

    @Test fun customSerializersAreLeftAlone() {
        val tree = f.encodeToSnowedValue(Custom(uuid)) as SnowedValue.Object
        assertEquals(SnowedValue.Str(uuid.toString()), tree.entries["id"])
        assertEquals(Custom(uuid), f.decodeFromByteArray(f.encodeToByteArray(Custom(uuid))))
    }
}
