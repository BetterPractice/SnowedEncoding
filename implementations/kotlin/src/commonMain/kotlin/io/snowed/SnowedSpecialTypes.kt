package io.snowed

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlin.jvm.JvmInline

// ── DateTime ──────────────────────────────────────────────────────────────────

/**
 * A point in time encoded as milliseconds since the Unix epoch (UTC) as
 * a [Double], matching the Snowed DateTime wire type (0x09).
 *
 * Negative values represent instants before the epoch. Fractional values
 * represent sub-millisecond precision.
 *
 * On the JVM, convert to/from `java.time.Instant` using the extension
 * functions in `SnowedJvmExtensions.kt`.
 */
@Serializable(with = SnowedDateTimeSerializer::class)
@JvmInline
value class SnowedDateTime(val millisSinceEpoch: Double)

internal object SnowedDateTimeSerializer : KSerializer<SnowedDateTime> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.SnowedDateTime")

    override fun serialize(encoder: Encoder, value: SnowedDateTime) =
        encoder.snowed("SnowedDateTime").encodeSnowedValue(SnowedValue.DateTime(value.millisSinceEpoch))

    override fun deserialize(decoder: Decoder): SnowedDateTime =
        SnowedDateTime(decoder.snowed("SnowedDateTime").valueAs<SnowedValue.DateTime>("DateTime").millisSinceEpoch)
}

// ── Decimal ───────────────────────────────────────────────────────────────────

/**
 * An arbitrary-precision decimal number stored as its canonical string (§5.9),
 * matching the Snowed Decimal wire type (0x92, or 0x12 for target 0.3): plain notation, no exponent, no trailing
 * zeros, no leading zeros, negative zero normalised to `"0"`.
 *
 * The constructor requires canonical form, so `SnowedDecimal("1.50")` throws; use
 * [SnowedDecimal.parse] to canonicalize. Decoding always yields canonical form.
 *
 * On the JVM, convert to/from `java.math.BigDecimal` with `toSnowedDecimal()` / `toBigDecimal()`.
 */
@Serializable(with = SnowedDecimalSerializer::class)
@JvmInline
value class SnowedDecimal(val value: String) {
    init {
        require(DecimalText.isCanonical(value)) {
            "Not a canonical Snowed decimal: \"${value.take(40)}\" (use SnowedDecimal.parse)"
        }
    }

    override fun toString() = value

    companion object {
        /**
         * Parses plain decimal text (optional `-`, digits, optional `.` and digits) into
         * canonical form: `"001.50"` → `"1.5"`, `"-0.0"` → `"0"`.
         * @throws IllegalArgumentException if [text] isn't plain decimal syntax.
         */
        fun parse(text: String): SnowedDecimal = SnowedDecimal(
            DecimalText.canonicalize(text) ?: throw IllegalArgumentException("Not a decimal: \"${text.take(40)}\"")
        )
    }
}

internal object SnowedDecimalSerializer : KSerializer<SnowedDecimal> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.SnowedDecimal")

    override fun serialize(encoder: Encoder, value: SnowedDecimal) =
        encoder.snowed("SnowedDecimal").encodeSnowedValue(SnowedValue.Decimal(value.value))

    override fun deserialize(decoder: Decoder): SnowedDecimal =
        SnowedDecimal(decoder.snowed("SnowedDecimal").valueAs<SnowedValue.Decimal>("Decimal").value)
}

// ── UUID ──────────────────────────────────────────────────────────────────────

/**
 * A UUID, matching the Snowed UUID wire type (0x93, or 0x13 for target 0.3): 16 bytes in RFC 4122 byte order.
 *
 * Immutable, with value equality. [toString] gives the lowercase hyphenated form.
 * On the JVM, convert to/from `java.util.UUID` with `toSnowedUuid()` / `toUuid()`.
 */
@Serializable(with = SnowedUuidSerializer::class)
class SnowedUuid(val mostSignificantBits: Long, val leastSignificantBits: Long) {

    /** From 16 bytes in RFC 4122 (big-endian) order. */
    constructor(bytes: ByteArray) : this(bigEndianLong(checkSize(bytes), 0), bigEndianLong(bytes, 8))

    /** A copy of the 16 bytes in RFC 4122 order. */
    val bytes: ByteArray get() = ByteArray(16) { i ->
        val word = if (i < 8) mostSignificantBits else leastSignificantBits
        (word ushr (8 * (7 - i % 8))).toByte()
    }

    override fun equals(other: Any?): Boolean =
        other is SnowedUuid && other.mostSignificantBits == mostSignificantBits &&
            other.leastSignificantBits == leastSignificantBits

    override fun hashCode(): Int = (mostSignificantBits xor leastSignificantBits).let { (it xor (it ushr 32)).toInt() }

    /** Lowercase hyphenated form, e.g. `550e8400-e29b-41d4-a716-446655440000`. */
    override fun toString(): String {
        val hex = bytes.joinToString("") { (it.toInt() and 0xFF).toString(16).padStart(2, '0') }
        return "${hex.substring(0, 8)}-${hex.substring(8, 12)}-${hex.substring(12, 16)}-" +
            "${hex.substring(16, 20)}-${hex.substring(20)}"
    }

    companion object {
        /**
         * Parses a UUID in hyphenated (`8-4-4-4-12`) or unhyphenated (32 hex digits) form.
         * @throws IllegalArgumentException if [text] is neither.
         */
        fun parse(text: String): SnowedUuid {
            val hex = when {
                text.length == 36 && listOf(8, 13, 18, 23).all { text[it] == '-' } -> text.replace("-", "")
                text.length == 32 -> text
                else -> throw IllegalArgumentException("Not a UUID: \"${text.take(40)}\"")
            }
            require(hex.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) { "Not a UUID: \"$text\"" }
            return SnowedUuid(ByteArray(16) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() })
        }

        private fun checkSize(bytes: ByteArray): ByteArray {
            require(bytes.size == 16) { "UUID must be exactly 16 bytes, got ${bytes.size}" }
            return bytes
        }

        private fun bigEndianLong(b: ByteArray, offset: Int): Long {
            var v = 0L
            for (i in 0 until 8) v = (v shl 8) or (b[offset + i].toLong() and 0xFF)
            return v
        }
    }
}

internal object SnowedUuidSerializer : KSerializer<SnowedUuid> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("io.snowed.SnowedUuid")

    override fun serialize(encoder: Encoder, value: SnowedUuid) =
        encoder.snowed("SnowedUuid").encodeSnowedValue(SnowedValue.Uuid(value))

    override fun deserialize(decoder: Decoder): SnowedUuid =
        decoder.snowed("SnowedUuid").valueAs<SnowedValue.Uuid>("UUID").uuid
}

// ── Access to the Snowed coders from serializers ──────────────────────────────

/** Implemented by every Snowed encoder, so serializers can write a [SnowedValue] directly. */
internal interface SnowedEncoderFacade {
    fun encodeSnowedValue(value: SnowedValue)
}

internal fun Encoder.snowed(type: String): SnowedEncoderFacade =
    this as? SnowedEncoderFacade
        ?: throw SnowedEncodeException("$type can only be serialized by SnowedFormat (got ${this::class.simpleName})")

internal fun Decoder.snowed(type: String): SnowedValueDecoder =
    this as? SnowedValueDecoder
        ?: throw SnowedDecodeException("$type can only be deserialized by SnowedFormat as a value, not a map key")
