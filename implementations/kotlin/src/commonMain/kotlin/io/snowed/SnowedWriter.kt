package io.snowed

/** Where a [SnowedWriter] sends its bytes: an in-memory [ByteArrayBuilder] or (on the JVM) an `OutputStream`. */
internal interface ByteSink {
    fun write(b: Int)
    fun write(src: ByteArray, offset: Int = 0, length: Int = src.size)
}

/**
 * Low-level writer that sends Snowed wire bytes to a [ByteSink] as they are produced.
 * Fixed-width values are little-endian. For [target] 0.4 the Binary family is 0x90–0x93 with
 * minimal varuint lengths (§3.3, §5.7); for 0.3 it's 0x10–0x13 with 8-byte lengths (§5.7.1).
 *
 * One writer writes one document. The Document Header is written only by
 * [writeDocumentHeader], once, before anything else; nested values never write one.
 */
internal class SnowedWriter(
    private val sink: ByteSink,
    private val maxDepth: Int = 64,
    private val target: EncodingTarget = EncodingTarget.V0_4,
) {

    /** Writes to an in-memory buffer; read it back with [toByteArray]. */
    constructor(maxDepth: Int = 64, target: EncodingTarget = EncodingTarget.V0_4) :
        this(ByteArrayBuilder(), maxDepth, target)

    /** Whether anything has been written yet: the header is only valid before the root value. */
    private var started = false

    /** Base of the Binary family for [target]: 0x90 (varuint length) or 0x10 (fixed length). */
    private val blobBase = if (target == EncodingTarget.V0_3) 0x10 else 0x90

    /**
     * Current Array/Object nesting (§7.2). Checked here so typed values, [SnowedValue] trees
     * and mixes of the two share one count, and nothing is written that a decoder would reject.
     */
    private var depth = 0

    private fun enter() {
        if (++depth > maxDepth) throw SnowedEncodeException("Maximum nesting depth ($maxDepth) exceeded")
    }

    /**
     * Type byte plus an 8-byte scalar, an 8-byte length (target 0.3) or a varuint length (up
     * to 10 bytes), sent to the sink in one call.
     */
    private val scratch = ByteArray(1 + Varuint.MAX_BYTES)

    /** The bytes written so far, when writing to the in-memory buffer. */
    fun toByteArray(): ByteArray =
        (sink as? ByteArrayBuilder)?.toByteArray() ?: error("SnowedWriter isn't writing to memory")

    /**
     * Writes the Document Header (§7.3) for [target] if it has one (0.4: `FE 01`; 0.3: none).
     * Must be the first call: a header anywhere but before the root value is invalid.
     */
    fun writeDocumentHeader() {
        check(!started) { "The Document Header must come before the root value" }
        started = true
        if (target == EncodingTarget.V0_4) sink.write(DOCUMENT_HEADER_V0_4)
    }

    // ── Primitives ────────────────────────────────────────────────────────────

    fun writeNull() { byte(0x00) }
    fun writeBool(v: Boolean) { byte(if (v) 0x03 else 0x02) }

    fun writeInt64(v: Long)       = writeFixed(0x04, v.toULong())
    fun writeUInt64(v: ULong)     = writeFixed(0x05, v)
    fun writeFloat64(v: Double)   = writeFixed(0x08, v.toBits().toULong())
    fun writeDateTime(ms: Double) = writeFixed(0x09, ms.toBits().toULong())

    fun writeBinary(bytes: ByteArray) = writeBlob(0, bytes)

    fun writeString(s: String) = writeBlob(1, utf8(s, "String"))

    /** Writes [s] in canonical form (§5.9). Throws if [s] isn't valid decimal syntax. */
    fun writeDecimal(s: String) {
        val canonical = DecimalText.canonicalize(s)
            ?: throw SnowedEncodeException("Invalid Decimal string \"${s.take(40)}\"")
        writeBlob(2, canonical.encodeToByteArray())
    }

    fun writeUuid(bytes: ByteArray) {
        if (bytes.size != 16) throw SnowedEncodeException("UUID must be exactly 16 bytes, got ${bytes.size}")
        writeBlob(3, bytes)
    }

    fun writeArrayBegin() { enter(); byte(0x40) }
    fun writeKeyValueArrayBegin() { enter(); byte(0x41) }

    /** Opens a pair Object of a Key-Value Array and writes its `k` key; the key value follows. */
    fun writePairKey() { writeObjectBegin(); writeKeyBytes(K) }

    /** Writes the `v` key of the open pair Object; the value follows, then [writeObjectEnd]. */
    fun writePairValueKey() = writeKeyBytes(V)
    fun writeArrayEnd()   { sink.write(0xFF); depth-- }

    fun writeObjectBegin() { enter(); byte(0x80) }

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

    /** A type byte that starts a value. */
    private fun byte(type: Int) {
        started = true
        sink.write(type)
    }

    /**
     * Binary-family value [subtype] (0 Binary, 1 String, 2 Decimal, 3 UUID): type byte, length,
     * payload. 0.4: 0x90 + subtype, varuint length (§3.3). 0.3: 0x10 + subtype, 8-byte LE length
     * (§5.7.1). The length is known up front, so this streams.
     */
    private fun writeBlob(subtype: Int, bytes: ByteArray) {
        started = true
        if (target == EncodingTarget.V0_3) return writeFixed(blobBase + subtype, bytes.size.toULong()).also { sink.write(bytes) }
        scratch[0] = (blobBase + subtype).toByte()
        val n = Varuint.encode(bytes.size.toULong(), scratch, 1)
        sink.write(scratch, 0, 1 + n)
        sink.write(bytes)
    }

    private fun writeFixed(type: Int, v: ULong) {
        started = true
        scratch[0] = type.toByte()
        for (i in 0 until 8) scratch[i + 1] = (v shr (8 * i)).toByte()
        sink.write(scratch, 0, 9)
    }
}

/** Document Header for target 0.4: marker 0xFE, revision 1 as a varuint (§7.3). */
private val DOCUMENT_HEADER_V0_4 = byteArrayOf(0xFE.toByte(), 0x01)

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
