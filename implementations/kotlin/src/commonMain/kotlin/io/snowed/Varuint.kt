package io.snowed

/**
 * Minimal unsigned LEB128 (`varuint`, spec §3.3): the length field of the varuint Binary family
 * (0x90–0xAF: Binary, String, Decimal, UUID and unknown subtypes) and the Document Header
 * revision (§7.3).
 */
internal object Varuint {
    /** The longest encoding: 64 bits in 7-bit groups. */
    const val MAX_BYTES = 10

    /**
     * Writes the shortest encoding of [value] into [dest] at [offset] and returns the number
     * of bytes written (1–10). [dest] must have [MAX_BYTES] free from [offset].
     */
    fun encode(value: ULong, dest: ByteArray, offset: Int = 0): Int {
        var v = value
        var i = offset
        while (true) {
            val group = (v and 0x7Fu).toInt()
            v = v shr 7
            if (v == 0uL) {
                dest[i++] = group.toByte()
                return i - offset
            }
            dest[i++] = (group or 0x80).toByte()
        }
    }

    /** The shortest encoding of [value] as a new array. */
    fun encode(value: ULong): ByteArray {
        val buf = ByteArray(MAX_BYTES)
        return buf.copyOf(encode(value, buf))
    }

    /**
     * Reads one varuint from [source]. Throws [SnowedDecodeException] for a non-minimal
     * encoding, a value above 2⁶⁴ − 1, or input that ends mid-encoding (§3.3).
     */
    fun read(source: ByteSource): ULong {
        var result = 0uL
        for (i in 0 until MAX_BYTES) {
            val b = try {
                source.readByte()
            } catch (e: SnowedDecodeException) {
                throw if (i == 0) e else SnowedDecodeException("Truncated varuint", e)
            }
            if (i == MAX_BYTES - 1 && b > 0x01) throw SnowedDecodeException("varuint overflows 64 bits")
            result = result or ((b and 0x7F).toULong() shl (7 * i))
            if (b and 0x80 == 0) {
                if (b == 0 && i > 0) throw SnowedDecodeException("Non-minimal varuint")
                return result
            }
        }
        // Ten bytes, the last with its continuation bit set: caught above (0x80 > 0x01).
        throw SnowedDecodeException("varuint overflows 64 bits")
    }
}
