package io.snowed

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

/**
 * A type-erased value in the Snowed binary format.
 *
 * Covers every type defined in the Snowed spec v0.4.0-draft except Vector (0x94), which is
 * still a draft and decodes as [Binary] for now. Use [SnowedFormat] to encode and decode typed
 * values; use this class when the document structure is not known at compile time.
 *
 * The Binary-family types each have two wire forms (§5.7.1): 0x90–0x93 with a varuint length
 * and the 0.3 form 0x10–0x13 with an 8-byte length. Both decode to the same value; which one
 * is written depends on [SnowedConfiguration.target].
 */
@Serializable(with = SnowedValueSerializer::class)
sealed class SnowedValue {
    /** Null (0x00) */
    object Null : SnowedValue() {
        override fun toString() = "Null"
    }

    /** Boolean (0x02 / 0x03) */
    data class Bool(val value: Boolean) : SnowedValue()

    /** Signed 64-bit integer (0x04) */
    data class Int64(val value: Long) : SnowedValue()

    /** Unsigned 64-bit integer (0x05) */
    data class UInt64(val value: ULong) : SnowedValue()

    /** IEEE 754 double-precision float (0x08) */
    data class Float64(val value: Double) : SnowedValue()

    /** Milliseconds since Unix epoch UTC, stored as Double (0x09) */
    data class DateTime(val millisSinceEpoch: Double) : SnowedValue()

    /**
     * Raw binary payload (0x90; 0x10 in the fixed-length form, §5.7.1). Immutable: the
     * constructor copies its argument and [bytes] returns a copy. Use [size] to check the
     * length without copying.
     */
    class Binary private constructor(internal val data: ByteArray, @Suppress("UNUSED_PARAMETER") owned: Boolean) : SnowedValue() {
        constructor(bytes: ByteArray) : this(bytes.copyOf(), true)

        /** A copy of the payload. */
        val bytes: ByteArray get() = data.copyOf()
        val size: Int get() = data.size

        override fun equals(other: Any?): Boolean = other is Binary && data.contentEquals(other.data)
        override fun hashCode(): Int = data.contentHashCode()
        override fun toString(): String {
            val shown = data.take(32).joinToString("") { (it.toInt() and 0xFF).toString(16).padStart(2, '0') }
            return "Binary(size=${data.size}, $shown${if (data.size > 32) "…" else ""})"
        }

        internal companion object {
            /** Wraps [bytes] without copying; the caller must not keep or mutate it. */
            fun adopt(bytes: ByteArray) = Binary(bytes, true)
        }
    }

    /** UTF-8 string (0x91, or 0x11) */
    data class Str(val value: String) : SnowedValue()

    /**
     * Arbitrary-precision decimal (0x92, or 0x12), held as its canonical string (§5.9): `"1.5"`, not
     * `"1.50"`. Use `SnowedDecimal.parse` to canonicalize other valid decimal text first.
     */
    data class Decimal(val value: String) : SnowedValue() {
        init {
            require(DecimalText.isCanonical(value)) { "Not a canonical Snowed decimal: \"${value.take(40)}\"" }
        }
    }

    /** UUID (0x93, or 0x13), exactly 16 bytes in RFC 4122 byte order. */
    data class Uuid(val uuid: SnowedUuid) : SnowedValue() {
        constructor(bytes: ByteArray) : this(SnowedUuid(bytes))

        /** A copy of the 16 bytes in RFC 4122 order. */
        val bytes: ByteArray get() = uuid.bytes
        override fun toString() = "Uuid($uuid)"
    }

    /** Ordered sequence of values (0x40) */
    data class Array(val elements: List<SnowedValue>) : SnowedValue()

    /**
     * A map (0x41, §5.11.1): ordered key/value pairs whose keys may be any value. Typed maps
     * (`Map<K, V>`) are written as this; records (`@Serializable` classes) as [Object].
     * Keys must be distinct: decoding fails on two equal keys.
     */
    data class KeyValueArray(val pairs: List<Pair<SnowedValue, SnowedValue>>) : SnowedValue()

    /** A record (0x80): field names to values. Keys must be 1–255 UTF-8 bytes to encode, and are NFC. */
    data class Object(val entries: Map<String, SnowedValue>) : SnowedValue()
}

/** Short type name for error messages. Never includes the payload. */
internal val SnowedValue.typeName: String get() = when (this) {
    is SnowedValue.Null     -> "Null"
    is SnowedValue.Bool     -> "Bool"
    is SnowedValue.Int64    -> "Int64"
    is SnowedValue.UInt64   -> "UInt64"
    is SnowedValue.Float64  -> "Float64"
    is SnowedValue.DateTime -> "DateTime"
    is SnowedValue.Binary   -> "Binary"
    is SnowedValue.Str      -> "String"
    is SnowedValue.Decimal  -> "Decimal"
    is SnowedValue.Uuid     -> "UUID"
    is SnowedValue.Array    -> "Array"
    is SnowedValue.KeyValueArray -> "KeyValueArray"
    is SnowedValue.Object   -> "Object"
}

/**
 * `KSerializer` for [SnowedValue]. Only works with [SnowedFormat], which hands it the
 * already-parsed value.
 */
internal object SnowedValueSerializer : KSerializer<SnowedValue> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("io.snowed.SnowedValue")

    override fun serialize(encoder: Encoder, value: SnowedValue) =
        encoder.snowed("SnowedValue").encodeSnowedValue(value)

    override fun deserialize(decoder: Decoder): SnowedValue =
        decoder.snowed("SnowedValue").value
}
