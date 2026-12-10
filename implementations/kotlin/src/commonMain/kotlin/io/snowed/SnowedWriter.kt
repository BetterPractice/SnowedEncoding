package io.snowed

/** Where a [SnowedWriter] sends its bytes: an in-memory [ByteArrayBuilder] or (on the JVM) an `OutputStream`. */
internal interface ByteSink {
    fun write(b: Int)
    fun write(src: ByteArray, offset: Int = 0, length: Int = src.size)
}

/**
 * Low-level writer that sends Snowed wire bytes to a [ByteSink] as they are produced.
 * Fixed-width values are little-endian; Binary-family lengths are minimal varuints (§3.3).
 */
internal class SnowedWriter(private val sink: ByteSink, private val maxDepth: Int = 64) {

    /** Writes to an in-memory buffer; read it back with [toByteArray]. */
    constructor(maxDepth: Int = 64) : this(ByteArrayBuilder(), maxDepth)

    /**
     * Current Array/Object nesting (§7.2). Checked here so typed values, [SnowedValue] trees
     * and mixes of the two share one count, and nothing is written that a decoder would reject.
     */
    private var depth = 0

    private fun enter() {
        if (++depth > maxDepth) throw SnowedEncodeException("Maximum nesting depth ($maxDepth) exceeded")
    }

    /**
     * Type byte plus an 8-byte scalar payload or a varuint length (up to 10 bytes), sent to
     * the sink in one call.
     */
    private val header = ByteArray(1 + Varuint.MAX_BYTES)

    /** The bytes written so far, when writing to the in-memory buffer. */
    fun toByteArray(): ByteArray =
        (sink as? ByteArrayBuilder)?.toByteArray() ?: error("SnowedWriter isn't writing to memory")

    // ── Primitives ────────────────────────────────────────────────────────────

    fun writeNull() { sink.write(0x00) }
    fun writeBool(v: Boolean) { sink.write(if (v) 0x03 else 0x02) }

    fun writeInt64(v: Long)       = writeHeader(0x04, v.toULong())
    fun writeUInt64(v: ULong)     = writeHeader(0x05, v)
    fun writeFloat64(v: Double)   = writeHeader(0x08, v.toBits().toULong())
    fun writeDateTime(ms: Double) = writeHeader(0x09, ms.toBits().toULong())

    fun writeBinary(bytes: ByteArray) = writeBlob(0x10, bytes)

    fun writeString(s: String) = writeBlob(0x11, utf8(s, "String"))

    /** Writes [s] in canonical form (§5.9). Throws if [s] isn't valid decimal syntax. */
    fun writeDecimal(s: String) {
        val canonical = DecimalText.canonicalize(s)
            ?: throw SnowedEncodeException("Invalid Decimal string \"${s.take(40)}\"")
        writeBlob(0x12, canonical.encodeToByteArray())
    }

    fun writeUuid(bytes: ByteArray) {
        if (bytes.size != 16) throw SnowedEncodeException("UUID must be exactly 16 bytes, got ${bytes.size}")
        writeBlob(0x13, bytes)
    }

    fun writeArrayBegin() { enter(); sink.write(0x40) }
    fun writeKeyValueArrayBegin() { enter(); sink.write(0x41) }

    /** Opens a pair Object of a Key-Value Array and writes its `k` key; the key value follows. */
    fun writePairKey() { writeObjectBegin(); writeKeyBytes(K) }

    /** Writes the `v` key of the open pair Object; the value follows, then [writeObjectEnd]. */
    fun writePairValueKey() = writeKeyBytes(V)
    fun writeArrayEnd()   { sink.write(0xFF); depth-- }

    fun writeObjectBegin() { enter(); sink.write(0x80) }

    fun writeObjectEnd() {
        sink.write(0x00) // zero-length key terminates object
        depth--
    }

    /** Writes an object key in NFC (§6.1): 1–255 UTF-8 bytes (§6). */
    fun writeKey(key: String) = writeKeyBytes(keyBytes(normalizeKey(key)))

    /** Writes a key already checked by [keyBytes]. */
    fun writeKeyBytes(bytes: ByteArray) {
        sink.write(bytes.size)
        sink.write(bytes)
    }

    // ── SnowedValue ───────────────────────────────────────────────────────────

    fun writeValue(value: SnowedValue) {
        when (value) {
            is SnowedValue.Null     -> writeNull()
            is SnowedValue.Bool     -> writeBool(value.value)
            is SnowedValue.Int64    -> writeInt64(value.value)
            is SnowedValue.UInt64   -> writeUInt64(value.value)
            is SnowedValue.Float64  -> writeFloat64(value.value)
            is SnowedValue.DateTime -> writeDateTime(value.millisSinceEpoch)
            is SnowedValue.Binary   -> writeBinary(value.data)
            is SnowedValue.Str      -> writeString(value.value)
            is SnowedValue.Decimal  -> writeDecimal(value.value)
            is SnowedValue.Uuid     -> writeUuid(value.uuid.bytes)
            is SnowedValue.Array    -> {
                writeArrayBegin()
                value.elements.forEach { writeValue(it) }
                writeArrayEnd()
            }
            is SnowedValue.KeyValueArray -> {
                writeKeyValueArrayBegin()
                for ((k, v) in value.pairs) {
                    writePairKey(); writeValue(k)
                    writePairValueKey(); writeValue(v)
                    writeObjectEnd()
                }
                writeArrayEnd()
            }
            is SnowedValue.Object   -> {
                writeObjectBegin()
                // Raw keys are distinct (it's a Map), so a collision needs a key that NFC changes:
                // its NFC form is another raw key, or another changed key's NFC form.
                var changed: HashSet<String>? = null
                value.entries.forEach { (k, v) ->
                    val nfc = normalizeKey(k)
                    if (nfc != k) {
                        val set = changed ?: HashSet<String>().also { changed = it }
                        if (nfc in value.entries || !set.add(nfc)) throw keyCollision(nfc)
                    }
                    writeKeyBytes(keyBytes(nfc))
                    writeValue(v)
                }
                writeObjectEnd()
            }
        }
    }

    // ── Internal ──────────────────────────────────────────────────────────────

    /** Type byte, varuint length (§3.3), payload. The length is known up front, so this streams. */
    private fun writeBlob(type: Int, bytes: ByteArray) {
        header[0] = type.toByte()
        val n = Varuint.encode(bytes.size.toULong(), header, 1)
        sink.write(header, 0, 1 + n)
        sink.write(bytes)
    }

    private fun writeHeader(type: Int, v: ULong) {
        header[0] = type.toByte()
        for (i in 0 until 8) header[i + 1] = (v shr (8 * i)).toByte()
        sink.write(header, 0, 9)
    }
}

private val K = byteArrayOf('k'.code.toByte())
private val V = byteArrayOf('v'.code.toByte())

internal fun keyCollision(nfc: String) = SnowedEncodeException(
    "Two object keys are both \"${nfc.take(60)}\" after NFC normalization (§6.1)"
)

/**
 * UTF-8 bytes of an object key that is already in NFC, checked against §6: 1–255 bytes (of
 * the normalized form), no lone surrogates.
 */
internal fun keyBytes(key: String): ByteArray {
    val bytes = utf8(key, "Object key")
    if (bytes.isEmpty()) throw SnowedEncodeException("Object key must not be empty (§6)")
    if (bytes.size > 255) throw SnowedEncodeException("Object key exceeds 255 bytes: \"${key.take(40)}...\"")
    return bytes
}

/** UTF-8 bytes of [s]; throws [SnowedEncodeException] for a lone surrogate instead of writing `?`. */
private fun utf8(s: String, what: String): ByteArray =
    try {
        s.encodeToByteArray(throwOnInvalidSequence = true)
    } catch (e: CharacterCodingException) {
        throw SnowedEncodeException("$what contains a lone surrogate and can't be encoded as UTF-8", e)
    }

/** Minimal growable byte buffer for KMP common code (no java.io dependency). */
internal class ByteArrayBuilder : ByteSink {
    private var buf = ByteArray(256)
    private var size = 0

    override fun write(b: Int) {
        ensureCapacity(1)
        buf[size++] = b.toByte()
    }

    override fun write(src: ByteArray, offset: Int, length: Int) {
        ensureCapacity(length)
        src.copyInto(buf, size, offset, offset + length)
        size += length
    }

    fun toByteArray(): ByteArray = buf.copyOf(size)

    private fun ensureCapacity(needed: Int) {
        if (needed > buf.size - size) {
            val required = size.toLong() + needed
            if (required > Int.MAX_VALUE - 8) throw SnowedEncodeException("Encoded output exceeds 2 GB")
            buf = buf.copyOf(maxOf(minOf(buf.size.toLong() * 2, Int.MAX_VALUE - 8L), required).toInt())
        }
    }
}
