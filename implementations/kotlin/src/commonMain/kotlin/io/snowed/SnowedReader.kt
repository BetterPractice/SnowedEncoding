package io.snowed

/** Where a [SnowedReader] gets its bytes: a [ByteArray] or (on the JVM) an `InputStream`. */
internal interface ByteSource {
    /** Reads one byte (0–255), or throws [SnowedDecodeException] at end of input. */
    fun readByte(): Int

    /**
     * Reads exactly [count] bytes, or throws [SnowedDecodeException] at end of input.
     * Implementations must not allocate [count] bytes before knowing that many exist.
     */
    fun readBytes(count: Int): ByteArray
}

internal class ArraySource(private val data: ByteArray) : ByteSource {
    private var pos = 0

    val remaining: Int get() = data.size - pos

    override fun readByte(): Int {
        if (pos >= data.size) throw SnowedDecodeException("Unexpected EOF")
        return data[pos++].toInt() and 0xFF
    }

    override fun readBytes(count: Int): ByteArray {
        // `count > data.size - pos`, not `pos + count > data.size`: the latter overflows.
        if (count < 0 || count > data.size - pos) throw SnowedDecodeException("Unexpected EOF")
        val slice = data.copyOfRange(pos, pos + count)
        pos += count
        return slice
    }
}

/**
 * Parses Snowed wire bytes into [SnowedValue]s. Fixed-width values are little-endian. The
 * Binary family has two forms that decode identically: 0x10–0x3F with an 8-byte length
 * (§5.7.1) and 0x90–0xAF with a minimal varuint length (§3.3, §5.7).
 *
 * Enforces [maxDepth] for Arrays and Objects (the root container is depth 1; scalars don't
 * count), applies [duplicateKeys], and validates UTF-8 and Decimal syntax.
 */
internal class SnowedReader(
    private val source: ByteSource,
    private val maxDepth: Int = 64,
    private val duplicateKeys: DuplicateKeyHandling = DuplicateKeyHandling.LastWins,
) {
    constructor(
        data: ByteArray,
        maxDepth: Int = 64,
        duplicateKeys: DuplicateKeyHandling = DuplicateKeyHandling.LastWins,
    ) : this(ArraySource(data), maxDepth, duplicateKeys)

    private var depth = 0

    /**
     * The revision named by the Document Header of the last document read by [readDocument] or
     * [readRoot], or `null` if it had none (§7.3).
     */
    var revision: ULong? = null
        private set

    /** Bytes left in a [ByteArray] source; 0 for a stream. */
    val remaining: Int get() = (source as? ArraySource)?.remaining ?: 0

    /** Reads one document and requires the buffer to be fully consumed (spec §7). */
    fun readRoot(): SnowedValue {
        val value = readDocument()
        if (remaining > 0) throw SnowedDecodeException("Trailing bytes after root value ($remaining)")
        return value
    }

    /**
     * Reads one document: an optional Document Header (§7.3), then the root value. Reads
     * nothing past the root value (§7.1). Any revision is accepted and parsing doesn't depend
     * on it; a malformed revision varuint, or a header with no root value, is an error.
     */
    fun readDocument(): SnowedValue {
        revision = null
        var first = source.readByte()
        if (first == DOCUMENT_HEADER) {
            revision = try {
                Varuint.read(source)
            } catch (e: SnowedDecodeException) {
                throw SnowedDecodeException("Malformed Document Header revision: ${e.message}", e)
            }
            first = try {
                source.readByte()
            } catch (e: SnowedDecodeException) {
                throw SnowedDecodeException("Document Header is not followed by a root value", e)
            }
        }
        return readValueWithType(first)
    }

    private fun readValueWithType(typeByte: Int): SnowedValue = when (typeByte) {
        // Booleans and Key-Value Array are defined subtypes with their own rules, so they're
        // matched before rounding down to the base type.
        0x02 -> SnowedValue.Bool(false)
        0x03 -> SnowedValue.Bool(true)
        0x41 -> readKeyValueArray()
        else -> when (baseType(typeByte)) {
            0x00 -> SnowedValue.Null
            0x04 -> if (typeByte == 0x05) SnowedValue.UInt64(readLE64()) else SnowedValue.Int64(readLE64().toLong())
            0x08 -> Double.fromBits(readLE64().toLong()).let {
                if (typeByte == 0x09) SnowedValue.DateTime(it) else SnowedValue.Float64(it)
            }
            0x10 -> readBlob(typeByte - 0x10, readLE64())
            0x90 -> readBlob(typeByte - 0x90, Varuint.read(source))
            0x40 -> readArray()
            0x80 -> readObject()
            SENTINEL -> throw SnowedDecodeException("Unexpected Sentinel (0xFF) in value position")
            else -> throw SnowedDecodeException(invalidTypeMessage(typeByte))
        }
    }

    /**
     * A Binary-family value, either form (§5.7.1): [subtype] 0 Binary, 1 String, 2 Decimal,
     * 3 UUID; any other is an unknown subtype (0x94 Vector among them), read as Binary.
     */
    private fun readBlob(subtype: Int, length: ULong): SnowedValue = when (subtype) {
        1 -> SnowedValue.Str(decodeUtf8(readPayload(length), "String"))
        2 -> {
            val text = decodeUtf8(readPayload(length), "Decimal")
            val canonical = DecimalText.canonicalize(text)
                ?: throw SnowedDecodeException("Invalid Decimal string \"${text.take(40)}\"")
            SnowedValue.Decimal(canonical)
        }
        3 -> {
            if (length != 16uL) throw SnowedDecodeException("UUID length must be 16, got $length")
            SnowedValue.Uuid(SnowedUuid(source.readBytes(16)))
        }
        else -> SnowedValue.Binary.adopt(readPayload(length))
    }

    private fun readKeyValueArray(): SnowedValue = nested {
        val pairs = ArrayList<Pair<SnowedValue, SnowedValue>>()
        val seen = HashSet<SnowedValue>()
        while (true) {
            val next = source.readByte()
            if (next == SENTINEL) break
            val element = readValueWithType(next)
            val entries = (element as? SnowedValue.Object)?.entries
            val k = entries?.get("k")
            val v = entries?.get("v")
            if (k == null || v == null || entries.size != 2) throw SnowedDecodeException(
                "Key-Value Array element ${pairs.size} must be an Object with exactly the keys k and v (§5.11.1)"
            )
            // Data-class equality is type + value; Float64 compares like Double.compare, so
            // 0.0 and -0.0 are different keys, as on the wire.
            if (!seen.add(k)) throw SnowedDecodeException("Key-Value Array has two pairs with the same key (§5.11.1)")
            pairs.add(k to v)
        }
        SnowedValue.KeyValueArray(pairs)
    }

    private fun readArray(): SnowedValue = nested {
        val elements = ArrayList<SnowedValue>()
        while (true) {
            val next = source.readByte()
            if (next == SENTINEL) break
            elements.add(readValueWithType(next))
        }
        SnowedValue.Array(elements)
    }

    private fun readObject(): SnowedValue = nested {
        val entries = LinkedHashMap<String, SnowedValue>()
        // NFC key → raw key, only for keys that NFC changed (§6.1). A pure-ASCII raw key
        // is its own NFC form, so it needs no entry.
        var rawOf: HashMap<String, String>? = null
        while (true) {
            // Any byte from 0x01 to 0xFF here is a key length, including 0x90–0xFF (§4.5).
            val keyLen = source.readByte()
            if (keyLen == 0x00) break
            val raw = decodeUtf8(source.readBytes(keyLen), "Object key")
            val key = normalizeKey(raw)
            val valueType = source.readByte()
            if (valueType == SENTINEL) break // Sentinel in value position; key is discarded
            if (key in entries) {
                val earlierRaw = rawOf?.get(key) ?: key
                if (earlierRaw != raw) throw SnowedDecodeException(
                    "Two object keys are both \"${key.take(60)}\" after NFC normalization (§6.1)"
                )
            } else if (key != raw) {
                // NFC can lengthen a key; every decoded key must be re-encodable (§6.1).
                val nfcBytes = key.encodeToByteArray().size
                if (nfcBytes > 255) throw SnowedDecodeException(
                    "Object key is $nfcBytes bytes after NFC normalization, over the 255-byte limit (§6.1)"
                )
                (rawOf ?: HashMap<String, String>().also { rawOf = it })[key] = raw
            }
            val value = readValueWithType(valueType)
            when (duplicateKeys) {
                DuplicateKeyHandling.LastWins -> entries[key] = value
                DuplicateKeyHandling.FirstWins -> if (key !in entries) entries[key] = value
                DuplicateKeyHandling.Error ->
                    if (entries.put(key, value) != null) throw SnowedDecodeException("Duplicate key \"$key\"")
            }
        }
        SnowedValue.Object(entries)
    }

    private inline fun nested(block: () -> SnowedValue): SnowedValue {
        if (++depth > maxDepth) throw SnowedDecodeException("Maximum nesting depth ($maxDepth) exceeded")
        try {
            return block()
        } finally {
            depth--
        }
    }

    private fun readLE64(): ULong {
        val b = source.readBytes(8)
        var v = 0uL
        for (i in 7 downTo 0) v = (v shl 8) or (b[i].toULong() and 0xFFu)
        return v
    }

    private fun readPayload(length: ULong): ByteArray {
        if (length > Int.MAX_VALUE.toULong()) throw SnowedDecodeException("Length $length exceeds platform maximum")
        return source.readBytes(length.toInt())
    }

    companion object {
        const val DOCUMENT_HEADER = 0xFE
        const val SENTINEL = 0xFF

        /** Returned by [baseType] for a byte that belongs to no base type (§4.5). */
        const val NO_BASE_TYPE = -1

        /**
         * The type-byte classification (§4.3–§4.5). Rounds a byte below 0xB0 down to its base
         * type: 0x00, 0x04, 0x08, 0x10 (fixed-length Binary), 0x40, 0x80, 0x90 (varuint
         * Binary); 0xFF is the Sentinel. Every other byte (reserved 0xB0–0xDF and 0xF0–0xFD,
         * Vector element types 0xE0–0xEF, the Document Header 0xFE) gives [NO_BASE_TYPE]: it's
         * a decode error wherever a value is expected, never rounded down.
         */
        fun baseType(b: Int): Int = when {
            b <= 0x03 -> 0x00
            b <= 0x07 -> 0x04
            b <= 0x0F -> 0x08
            b <= 0x3F -> 0x10
            b <= 0x7F -> 0x40
            b <= 0x8F -> 0x80
            b <= 0xAF -> 0x90
            b == SENTINEL -> SENTINEL
            else -> NO_BASE_TYPE
        }

        private fun invalidTypeMessage(b: Int): String {
            val hex = "0x" + b.toString(16).uppercase().padStart(2, '0')
            return when {
                b == DOCUMENT_HEADER -> "Document Header (0xFE) is only valid before the root value (§7.3)"
                b in 0xE0..0xEF -> "Type byte $hex is a Vector element type, not valid as a value (§4.5)"
                else -> "Reserved type byte $hex (§4.5)"
            }
        }
    }
}

private fun decodeUtf8(bytes: ByteArray, what: String): String =
    try {
        bytes.decodeToString(throwOnInvalidSequence = true)
    } catch (e: CharacterCodingException) {
        throw SnowedDecodeException("$what is not valid UTF-8", e)
    }
