package io.snowed

import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule
import kotlinx.serialization.serializer
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.math.BigDecimal
import java.time.Instant
import java.util.UUID
import kotlin.math.floor
import kotlin.math.roundToLong

// ── Streaming I/O ─────────────────────────────────────────────────────────────

/**
 * Encodes [value] to [stream] as one document, as it is serialized: a Document Header (unless
 * suppressed or targeting 0.3, see [SnowedConfiguration.Builder.writeDocumentHeader]) and then
 * the value. Each call writes its own header, so a stream of several values has one per value. without building the whole encoding in
 * memory. Scalars, keys and length prefixes are collected in a small buffer; a `ByteArray` of
 * 8 KB or more is written straight to [stream] from the caller's array, so it is copied once.
 *
 * All bytes are written to [stream] before this returns, but [stream] is not flushed: call
 * `flush()` when the message should go out (e.g. after the last value of a batch).
 *
 * If encoding fails (a [SnowedEncodeException], or any exception from a custom serializer), the
 * bytes written before the failure have already been sent, so the stream no longer holds whole
 * values: close the connection. To write all or nothing, encode first:
 * `stream.write(snowed.encodeToByteArray(value))`. An [IOException] from [stream] propagates
 * unchanged.
 */
fun <T> SnowedFormat.encodeTo(stream: OutputStream, serializer: SerializationStrategy<T>, value: T) {
    val sink = OutputStreamSink(stream)
    encodeTo(newWriter(sink), serializer, value)
    sink.drain()
}

/** Reified overload of [encodeTo]. */
inline fun <reified T> SnowedFormat.encodeTo(stream: OutputStream, value: T) =
    encodeTo(stream, serializersModule.serializer<T>(), value)

/**
 * Reads exactly one Snowed document from [stream] (spec §7.1), an optional Document Header and
 * its root value, and leaves the stream positioned just after the value, so a stream carrying
 * several values can be read by calling this repeatedly.
 *
 * Reads only the bytes the value needs, so for performance pass a `BufferedInputStream` (and
 * keep reading from that same buffered stream). The whole value is held in memory while it's
 * decoded. Throws [SnowedDecodeException] if the stream ends mid-value or the value is invalid;
 * an [IOException] from [stream] propagates unchanged.
 */
fun <T> SnowedFormat.decodeFrom(stream: InputStream, deserializer: DeserializationStrategy<T>): T =
    decodeOwnedTree(deserializer, newReader(InputStreamSource(stream)).readDocument())

/** Reified overload of [decodeFrom]. */
inline fun <reified T> SnowedFormat.decodeFrom(stream: InputStream): T =
    decodeFrom(stream, serializersModule.serializer<T>())

/** Buffers small writes for an [OutputStream]; large ones go straight through. */
internal class OutputStreamSink(private val out: OutputStream) : ByteSink {
    private val buf = ByteArray(8 * 1024)
    private var size = 0

    override fun write(b: Int) {
        if (size == buf.size) drain()
        buf[size++] = b.toByte()
    }

    override fun write(src: ByteArray, offset: Int, length: Int) {
        if (length > buf.size - size) {
            drain()
            if (length >= buf.size) {
                out.write(src, offset, length)
                return
            }
        }
        src.copyInto(buf, size, offset, offset + length)
        size += length
    }

    /** Writes the buffered bytes to the stream (without flushing it). */
    fun drain() {
        if (size > 0) out.write(buf, 0, size)
        size = 0
    }
}

/** Reads from an [InputStream] without reading past the current value. */
internal class InputStreamSource(private val stream: InputStream) : ByteSource {

    override fun readByte(): Int {
        val b = stream.read()
        if (b < 0) throw SnowedDecodeException("Unexpected EOF")
        return b
    }

    override fun readBytes(count: Int): ByteArray {
        if (count < 0) throw SnowedDecodeException("Negative length")
        // Up to CHUNK, read straight into the result. Beyond that, don't trust the declared
        // length: a hostile prefix must not make us allocate gigabytes before the stream runs
        // out. Read fixed-size chunks and join them once at the end.
        if (count <= CHUNK) return ByteArray(count).also { readFully(it, 0, count) }
        val chunks = ArrayList<ByteArray>()
        var remaining = count
        while (remaining > 0) {
            val chunk = ByteArray(minOf(remaining, CHUNK))
            readFully(chunk, 0, chunk.size)
            chunks.add(chunk)
            remaining -= chunk.size
        }
        val result = ByteArray(count)
        var pos = 0
        for (c in chunks) { c.copyInto(result, pos); pos += c.size }
        return result
    }

    private fun readFully(buf: ByteArray, offset: Int, length: Int) {
        var filled = 0
        while (filled < length) {
            val n = stream.read(buf, offset + filled, length - filled)
            if (n < 0) throw SnowedDecodeException("Unexpected EOF")
            filled += n
        }
    }

    private companion object {
        const val CHUNK = 1024 * 1024
    }
}

// ── java.util.UUID ────────────────────────────────────────────────────────────

/**
 * Converts a [UUID] to a [SnowedUuid]. `mostSignificantBits` / `leastSignificantBits` are
 * already the RFC 4122 big-endian halves, so no byte swapping is needed.
 */
fun UUID.toSnowedUuid(): SnowedUuid = SnowedUuid(mostSignificantBits, leastSignificantBits)

/** Converts a [SnowedUuid] back to a [UUID]. */
fun SnowedUuid.toUuid(): UUID = UUID(mostSignificantBits, leastSignificantBits)

// ── java.math.BigDecimal ──────────────────────────────────────────────────────

/**
 * Converts a [BigDecimal] to a [SnowedDecimal] in canonical form (§5.9).
 *
 * Note: scale is not preserved — `1.00` encodes as `"1"`.
 */
fun BigDecimal.toSnowedDecimal(): SnowedDecimal = SnowedDecimal.parse(toPlainString())

/** Converts a [SnowedDecimal] back to a [BigDecimal]. */
fun SnowedDecimal.toBigDecimal(): BigDecimal = BigDecimal(value)

// ── java.time.Instant ─────────────────────────────────────────────────────────

/**
 * Converts an [Instant] to a [SnowedDateTime], keeping sub-millisecond precision as the
 * fraction. Float64 has about 15–16 significant digits, so for present-day dates the
 * fraction is accurate to roughly a microsecond; nanoseconds are rounded.
 */
fun Instant.toSnowedDateTime(): SnowedDateTime =
    SnowedDateTime(epochSecond * 1000.0 + nano / 1_000_000.0)

/**
 * Converts a [SnowedDateTime] to an [Instant], rounding down to the millisecond and keeping
 * the fraction as nanoseconds: `-1.5` ms is 2 ms before the epoch plus 0.5 ms.
 * @throws IllegalArgumentException if the value is NaN or infinite.
 * @throws java.time.DateTimeException if it is outside [Instant]'s range.
 */
fun SnowedDateTime.toInstant(): Instant {
    val ms = millisSinceEpoch
    require(ms.isFinite()) { "DateTime $ms is not a finite instant" }
    val wholeMs = floor(ms)
    val nanos = ((ms - wholeMs) * 1_000_000.0).roundToLong()
    return Instant.ofEpochMilli(wholeMs.toLong()).plusNanos(nanos)
}

// ── Serializers for JVM types ─────────────────────────────────────────────────

/**
 * Writes `java.util.UUID` as Snowed UUID (0x93, or 0x13 for target 0.3). Use per property with
 * `@Serializable(with = JavaUuidSerializer::class)`, or for every `@Contextual` UUID by adding
 * [SnowedJvmModule] to the format's `serializersModule`.
 */
object JavaUuidSerializer : KSerializer<UUID> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.JavaUuid")
    override fun serialize(encoder: Encoder, value: UUID) = SnowedUuidSerializer.serialize(encoder, value.toSnowedUuid())
    override fun deserialize(decoder: Decoder): UUID = SnowedUuidSerializer.deserialize(decoder).toUuid()
}

/** Writes `java.math.BigDecimal` as Snowed Decimal (0x92, or 0x12 for target 0.3). Scale is not preserved. See [JavaUuidSerializer]. */
object BigDecimalSerializer : KSerializer<BigDecimal> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.BigDecimal")
    override fun serialize(encoder: Encoder, value: BigDecimal) = SnowedDecimalSerializer.serialize(encoder, value.toSnowedDecimal())
    override fun deserialize(decoder: Decoder): BigDecimal = SnowedDecimalSerializer.deserialize(decoder).toBigDecimal()
}

/** Writes `java.time.Instant` as Snowed DateTime (0x09). See [JavaUuidSerializer] and [toSnowedDateTime]. */
object InstantSerializer : KSerializer<Instant> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.Instant")
    override fun serialize(encoder: Encoder, value: Instant) = SnowedDateTimeSerializer.serialize(encoder, value.toSnowedDateTime())
    override fun deserialize(decoder: Decoder): Instant {
        val dt = SnowedDateTimeSerializer.deserialize(decoder)
        return try {
            dt.toInstant()
        } catch (e: java.time.DateTimeException) {
            throw SnowedDecodeException("DateTime ${dt.millisSinceEpoch} is outside Instant's range", e)
        }
    }
}

/** Contextual serializers for `UUID`, `BigDecimal` and `Instant`, for `@Contextual` properties. */
val SnowedJvmModule: SerializersModule = SerializersModule {
    contextual(UUID::class, JavaUuidSerializer)
    contextual(BigDecimal::class, BigDecimalSerializer)
    contextual(Instant::class, InstantSerializer)
}
