package io.snowed

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import java.io.BufferedInputStream
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.io.PipedInputStream
import java.io.PipedOutputStream
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertSame
import kotlin.test.assertTrue

@Serializable private data class Packet(val id: Int, val payload: ByteArray, val note: String) {
    override fun equals(other: Any?) = other is Packet && id == other.id && note == other.note && payload.contentEquals(other.payload)
    override fun hashCode() = id
}

/** A serializer that (wrongly) writes nothing. */
private object WritesNothing : KSerializer<String> {
    override val descriptor = PrimitiveSerialDescriptor("WritesNothing", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: String) {}
    override fun deserialize(decoder: Decoder) = decoder.decodeString()
}
@Serializable private data class HasBadField(@Serializable(with = WritesNothing::class) val s: String, val n: Int)

/** Records every write call, keeping the array passed in. */
private class RecordingStream : OutputStream() {
    val out = ByteArrayOutputStream()
    val bulkWrites = mutableListOf<Pair<ByteArray, Int>>()
    var flushes = 0
    override fun write(b: Int) = out.write(b)
    override fun write(b: ByteArray, off: Int, len: Int) { bulkWrites += b to len; out.write(b, off, len) }
    override fun flush() { flushes++ }
}

class StreamingTest {
    private val f = SnowedFormat()

    @Test fun streamedBytesMatchEncodeToByteArray() {
        val p = Packet(7, ByteArray(100_000) { it.toByte() }, "hello")
        val s = RecordingStream()
        f.encodeTo(s, p)
        assertContentEquals(f.encodeToByteArray(p), s.out.toByteArray())
    }

    @Test fun largeBlobGoesStraightFromCallersArray() {
        val payload = ByteArray(64 * 1024) { 1 }
        val s = RecordingStream()
        f.encodeTo(s, Packet(1, payload, "x"))
        // The payload was handed to the stream itself: no intermediate copy.
        assertTrue(s.bulkWrites.any { (array, len) -> array === payload && len == payload.size })
    }

    @Test fun smallWritesAreBuffered() {
        val s = RecordingStream()
        f.encodeTo(s, List(1000) { it })
        assertEquals(2, s.bulkWrites.size) // 1 + 1000×9 + 1 bytes = two 8 KB buffer drains
    }

    @Test fun encodeToDoesNotFlush() {
        val s = RecordingStream()
        f.encodeTo(s, Packet(1, byteArrayOf(1), "x"))
        assertEquals(0, s.flushes)
    }

    @Test fun manyValuesOverAPipe() {
        val input = PipedInputStream(64 * 1024)
        val output = PipedOutputStream(input)
        val packets = List(50) { Packet(it, ByteArray(it * 1000) { b -> b.toByte() }, "n$it") }
        val writer = thread {
            output.use { o -> packets.forEach { f.encodeTo(o, it) } }
        }
        val buffered = BufferedInputStream(input)
        val received = List(packets.size) { f.decodeFrom<Packet>(buffered) }
        writer.join()
        assertEquals(packets, received)
        assertEquals(-1, buffered.read())
    }

    @Test fun blobOverOneMegabyteFromStream() {
        val p = Packet(1, ByteArray(3 * 1024 * 1024 + 17) { (it * 31).toByte() }, "big")
        assertEquals(p, f.decodeFrom<Packet>(ByteArrayInputStream(f.encodeToByteArray(p))))
    }

    @Test fun badLengthsFromStream() {
        fun decode(vararg b: Int) = f.decodeFrom<SnowedValue>(ByteArrayInputStream(ByteArray(b.size) { b[it].toByte() }))
        // Hostile length (Int.MAX_VALUE) with 3 bytes behind it: EOF, not a 2 GB allocation.
        assertFailsWith<SnowedDecodeException> { decode(0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0x07, 1, 2, 3) }
        assertFailsWith<SnowedDecodeException> { decode(0x10, 0xFF, 0xFF, 0xFF, 0x7F, 0, 0, 0, 0, 1, 2, 3) }
        assertFailsWith<SnowedDecodeException> { decode(0x90, 0x80) }       // truncated varuint
        assertFailsWith<SnowedDecodeException> { decode(0x10, 0x02, 0x00) } // truncated fixed length
        assertFailsWith<SnowedDecodeException> { decode(0x93, 0x90, 0x00) } // non-minimal
        assertEquals(SnowedValue.Str("hi"), decode(0x91, 0x02, 'h'.code, 'i'.code))
        assertEquals(SnowedValue.Str("hi"), decode(0x11, 0x02, 0, 0, 0, 0, 0, 0, 0, 'h'.code, 'i'.code))
    }

    @Test fun eachStreamedValueHasItsOwnHeader() {
        val out = ByteArrayOutputStream()
        f.encodeTo(out, "a")
        f.encodeTo(out, 1L)
        f.encodeTo(out, byteArrayOf(7))
        assertEquals(
            "FE 01 91 01 61 FE 01 04 01 00 00 00 00 00 00 00 FE 01 90 01 07",
            out.toByteArray().joinToString(" ") { "%02X".format(it.toInt() and 0xFF) },
        )
        val input = ByteArrayInputStream(out.toByteArray())
        assertEquals("a", f.decodeFrom<String>(input))
        assertEquals(1L, f.decodeFrom<Long>(input))
        assertContentEquals(byteArrayOf(7), f.decodeFrom<ByteArray>(input))
        assertEquals(-1, input.read())
    }

    @Test fun streamMixesHeadersRevisionsAndForms() {
        // 0.3 value (no header), revision-2 header, 0.4 value, suppressed header.
        val out = ByteArrayOutputStream()
        SnowedFormat { target = EncodingTarget.V0_3 }.encodeTo(out, "a")
        out.write(byteArrayOf(0xFE.toByte(), 0x02, 0x00))
        f.encodeTo(out, "b")
        SnowedFormat { writeDocumentHeader = false }.encodeTo(out, "c")
        val input = ByteArrayInputStream(out.toByteArray())
        assertEquals("a", f.decodeFrom<String>(input))
        assertEquals(null, f.decodeFrom<String?>(input))
        assertEquals("b", f.decodeFrom<String>(input))
        assertEquals("c", f.decodeFrom<String>(input))
        assertEquals(-1, input.read())
    }

    @Test fun streamHeaderErrors() {
        fun decode(vararg b: Int) = f.decodeFrom<SnowedValue>(ByteArrayInputStream(ByteArray(b.size) { b[it].toByte() }))
        assertFailsWith<SnowedDecodeException> { decode(0xFE, 0x01) }             // header, then end of stream
        assertFailsWith<SnowedDecodeException> { decode(0xFE, 0x01, 0xFE, 0x01, 0x00) }
        assertFailsWith<SnowedDecodeException> { decode(0xFE, 0x81, 0x00, 0x00) } // non-minimal revision
        assertFailsWith<SnowedDecodeException> { decode(0xC0) }
        // The stream isn't read past the root value.
        val input = ByteArrayInputStream(byteArrayOf(0xFE.toByte(), 0x01, 0x00, 0x55))
        assertEquals(SnowedValue.Null, f.decodeFrom<SnowedValue>(input))
        assertEquals(0x55, input.read())
    }

    @Test fun ioExceptionsPropagateUnchanged() {
        val failingOut = object : OutputStream() {
            override fun write(b: Int) = throw IOException("connection reset")
            override fun write(b: ByteArray, off: Int, len: Int) = throw IOException("connection reset")
        }
        assertFailsWith<IOException> { f.encodeTo(failingOut, ByteArray(100_000)) }
        val failingIn = object : InputStream() {
            override fun read() = throw IOException("connection reset")
        }
        assertFailsWith<IOException> { f.decodeFrom<Int>(failingIn) }
    }

    @Test fun serializerWritingNoValueIsRejected() {
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray(HasBadField("x", 1)) }
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray(WritesNothing, "x") }
    }

    @Test fun decodedByteArrayDoesNotAliasCallersTree() {
        val tree = SnowedValue.Binary(byteArrayOf(1, 2, 3))
        val decoded = f.decodeFromSnowedValue<ByteArray>(tree)
        decoded[0] = 9
        assertContentEquals(byteArrayOf(1, 2, 3), tree.bytes)
    }

    @Test fun encodeToSnowedValueStillWorks() {
        val v = f.encodeToSnowedValue(Packet(2, byteArrayOf(5), "t")) as SnowedValue.Object
        assertEquals(SnowedValue.Binary(byteArrayOf(5)), v.entries["payload"])
        assertSame(SnowedValue.Null, f.encodeToSnowedValue<String?>(null))
    }
}
