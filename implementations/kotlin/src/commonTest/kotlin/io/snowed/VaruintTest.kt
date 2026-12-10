package io.snowed

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

/** Minimal unsigned LEB128 lengths of the 0x90 Binary family (spec §3.3). */
class VaruintTest {
    private fun bytes(vararg b: Int) = ByteArray(b.size) { b[it].toByte() }

    private fun read(vararg b: Int): ULong = Varuint.read(ArraySource(bytes(*b)))

    private val cases: List<Pair<ULong, ByteArray>> = listOf(
        0uL to bytes(0x00),
        5uL to bytes(0x05),
        127uL to bytes(0x7F),
        128uL to bytes(0x80, 0x01),
        300uL to bytes(0xAC, 0x02),
        16_383uL to bytes(0xFF, 0x7F),
        16_384uL to bytes(0x80, 0x80, 0x01),
        Int.MAX_VALUE.toULong() to bytes(0xFF, 0xFF, 0xFF, 0xFF, 0x07),
        ULong.MAX_VALUE to bytes(0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01),
    )

    @Test fun encodesShortestForm() {
        for ((value, wire) in cases) assertContentEquals(wire, Varuint.encode(value), "$value")
    }

    @Test fun encodesAtOffset() {
        val buf = ByteArray(12)
        assertEquals(2, Varuint.encode(300uL, buf, 3))
        assertContentEquals(bytes(0, 0, 0, 0xAC, 0x02, 0), buf.copyOf(6))
        assertEquals(Varuint.MAX_BYTES, Varuint.encode(ULong.MAX_VALUE, buf, 2))
    }

    @Test fun decodesAndConsumesExactly() {
        for ((value, wire) in cases) {
            val source = ArraySource(wire + bytes(0xAA))
            assertEquals(value, Varuint.read(source), "$value")
            assertEquals(1, source.remaining, "$value")
        }
    }

    @Test fun rejectsNonMinimal() {
        assertFailsWith<SnowedDecodeException> { read(0x80, 0x00) }        // 0 padded
        assertFailsWith<SnowedDecodeException> { read(0x85, 0x00) }        // 5 padded
        assertFailsWith<SnowedDecodeException> { read(0x90, 0x00) }        // 16 padded (UUID length)
        assertFailsWith<SnowedDecodeException> { read(0xFF, 0x80, 0x00) }  // 127 padded twice
        assertFailsWith<SnowedDecodeException> {
            read(0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00)
        }
    }

    @Test fun rejectsOverflow() {
        // 10th byte > 0x01: above 2⁶⁴ − 1.
        assertFailsWith<SnowedDecodeException> { read(0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02) }
        assertFailsWith<SnowedDecodeException> { read(0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7F) }
        // 10th byte with its continuation bit set: more than 10 bytes.
        assertFailsWith<SnowedDecodeException> {
            read(0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x00)
        }
        assertFailsWith<SnowedDecodeException> {
            read(0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01)
        }
    }

    @Test fun rejectsTruncation() {
        assertFailsWith<SnowedDecodeException> { read() }
        assertFailsWith<SnowedDecodeException> { read(0x80) }
        assertFailsWith<SnowedDecodeException> { read(0xFF, 0xFF) }
        assertFailsWith<SnowedDecodeException> { read(0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF) }
    }

    @Test fun binaryLengthBoundariesRoundTrip() {
        for (size in listOf(0, 127, 128, 16_383, 16_384)) {
            val data = ByteArray(size) { it.toByte() }
            val w = SnowedWriter()
            w.writeBinary(data)
            val wire = w.toByteArray()
            assertContentEquals(Varuint.encode(size.toULong()), wire.copyOfRange(1, wire.size - size), "$size")
            assertEquals(SnowedValue.Binary(data), SnowedReader(wire).readRoot(), "$size")
        }
    }

    @Test fun badLengthsAreDecodeErrors() {
        fun decode(vararg b: Int) = SnowedReader(bytes(*b)).readRoot()
        assertFailsWith<SnowedDecodeException> { decode(0x91, 0x85, 0x00, 0x68, 0x65, 0x6C, 0x6C, 0x6F) }
        assertFailsWith<SnowedDecodeException> { decode(0x90, 0x80) }
        assertFailsWith<SnowedDecodeException> { decode(0x95, 0x80, 0x00) }
        assertFailsWith<SnowedDecodeException> { decode(0x92, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02) }
        // The varuint rules don't apply to the fixed-length form: 0x85 0x00 … is a length of 133.
        assertFailsWith<SnowedDecodeException> { decode(0x11, 0x85, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00) }
    }
}
