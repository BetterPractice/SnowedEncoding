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
 * Parses Snowed wire bytes into [SnowedValue]s. Fixed-width values are little-endian;
 * Binary-family lengths are minimal varuints (§3.3).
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

    /** Bytes left in a [ByteArray] source; 0 for a stream. */
    val remaining: Int get() = (source as? ArraySource)?.remaining ?: 0

    /** Reads one value and requires the buffer to be fully consumed (spec §7). */
    fun readRoot(): SnowedValue {
        val value = readValue()
        if (remaining > 0) throw SnowedDecodeException("Trailing bytes after root value ($remaining)")
        return value
    }

    fun readValue(): SnowedValue = readValueWithType(source.readByte())

    // 0x41 (Key-Value Array) is a defined Array subtype with its own rules, so it's matched
    // before rounding down to the base type. Every value-type byte (root, Array element,
    // Object value, Key-Value Array pair) comes through here, so this is where reserved
    // bytes (0x90–0xFE, §4.5) are rejected.
    private fun readValueWithType(typeByte: Int): SnowedValue = when (if (typeByte == 0x41) 0x41 else baseType(typeByte)) {
        0x00 -> when (typeByte) {
            0x02 -> SnowedValue.Bool(false)
            0x03 -> SnowedValue.Bool(true)
            else -> SnowedValue.Null
        }
        0x04 -> when (typeByte) {
            0x05 -> SnowedValue.UInt64(readLE64())
            else -> SnowedValue.Int64(readLE64().toLong())
        }
        0x08 -> when (typeByte) {
            0x09 -> SnowedValue.DateTime(Double.fromBits(readLE64().toLong()))
            else -> SnowedValue.Float64(Double.fromBits(readLE64().toLong()))
        }
        0x10 -> when (typeByte) {
            0x11 -> SnowedValue.Str(readLengthPrefixedString("String"))
            0x12 -> {
                val text = readLengthPrefixedString("Decimal")
                val canonical = DecimalText.canonicalize(text)
                    ?: throw SnowedDecodeException("Invalid Decimal string \"${text.take(40)}\"")
                SnowedValue.Decimal(canonical)
            }
            0x13 -> {
                val len = Varuint.read(source)
                if (len != 16uL) throw SnowedDecodeException("UUID length must be 16, got $len")
                SnowedValue.Uuid(SnowedUuid(source.readBytes(16)))
            }
            else -> SnowedValue.Binary.adopt(readLengthPrefixedBytes())
        }
        0x41 -> nested {
            val pairs = ArrayList<Pair<SnowedValue, SnowedValue>>()
            val seen = HashSet<SnowedValue>()
            while (true) {
                val next = source.readByte()
                if (next == 0xFF) break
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
        0x40 -> nested {
            val elements = ArrayList<SnowedValue>()
            while (true) {
                val next = source.readByte()
                if (next == 0xFF) break
                elements.add(readValueWithType(next))
            }
            SnowedValue.Array(elements)
        }
        0x80 -> nested {
            val entries = LinkedHashMap<String, SnowedValue>()
            // NFC key → raw key, only for keys that NFC changed (§6.1). A pure-ASCII raw key
            // is its own NFC form, so it needs no entry.
            var rawOf: HashMap<String, String>? = null
            while (true) {
                val keyLen = source.readByte()
                if (keyLen == 0x00) break
                val raw = decodeUtf8(source.readBytes(keyLen), "Object key")
                val key = normalizeKey(raw)
                val valueType = source.readByte()
                if (valueType == 0xFF) break // Sentinel in value position; key is discarded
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
        RESERVED -> throw SnowedDecodeException(
            "Reserved type byte 0x${typeByte.toString(16).uppercase()} (0x90–0xFE are reserved, §4.5)"
        )
        else -> throw SnowedDecodeException("Unexpected Sentinel (0xFF) in value position")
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

    private fun readLengthPrefixedBytes(): ByteArray {
        val len = Varuint.read(source)
        if (len > Int.MAX_VALUE.toULong()) throw SnowedDecodeException("Length $len exceeds platform maximum")
        return source.readBytes(len.toInt())
    }

    private fun readLengthPrefixedString(what: String): String = decodeUtf8(readLengthPrefixedBytes(), what)

    companion object {
        /** [baseType]'s result for a reserved type byte (0x90–0xFE, §4.5): no base type. */
        const val RESERVED = -1

        /**
         * §4.3–§4.5: the base type whose range holds type byte [b] (an unknown subtype rounds
         * down to it), [RESERVED] for 0x90–0xFE, which are never rounded down, or 0xFF for the
         * Sentinel. Only for value-type position: a key length (§6) is a plain byte count.
         */
        fun baseType(b: Int): Int = when {
            b <= 0x03 -> 0x00
            b <= 0x07 -> 0x04
            b <= 0x0F -> 0x08
            b <= 0x3F -> 0x10
            b <= 0x7F -> 0x40
            b <= 0x8F -> 0x80
            b <= 0xFE -> RESERVED
            else      -> 0xFF
        }
    }
}

private fun decodeUtf8(bytes: ByteArray, what: String): String =
    try {
        bytes.decodeToString(throwOnInvalidSequence = true)
    } catch (e: CharacterCodingException) {
        throw SnowedDecodeException("$what is not valid UTF-8", e)
    }
