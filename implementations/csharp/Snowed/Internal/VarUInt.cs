namespace Snowed.Internal;

/// <summary>
/// Minimal unsigned LEB128 (<c>varuint</c>, spec §3.3), used for the lengths of the
/// varuint Binary family (0x90–0xAF, §5.7) and the Document Header revision (§7.3).
/// 7 bits per byte, least significant group first, high bit set on every byte but the last.
/// </summary>
internal static class VarUInt
{
    /// <summary>Longest encoding of a 64-bit value.</summary>
    internal const int MaxLength = 10;

    /// <summary>Writes the shortest encoding of <paramref name="value"/> into <paramref name="dest"/>.</summary>
    /// <returns>The number of bytes written (1–10).</returns>
    internal static int Encode(ulong value, Span<byte> dest)
    {
        int n = 0;
        while (value >= 0x80)
        {
            dest[n++] = (byte)(value | 0x80);
            value >>= 7;
        }
        dest[n++] = (byte)value;
        return n;
    }

    /// <summary>Writes the shortest encoding of <paramref name="value"/> to <paramref name="stream"/>.</summary>
    internal static void Write(Stream stream, ulong value)
    {
        Span<byte> buf = stackalloc byte[MaxLength];
        stream.Write(buf[..Encode(value, buf)]);
    }

    /// <summary>
    /// Reads a varuint from <paramref name="data"/> starting at <paramref name="pos"/>, advancing it.
    /// </summary>
    /// <exception cref="SnowedException">
    /// The encoding is truncated, non-minimal (final <c>0x00</c> byte after the first), or overflows 64 bits.
    /// </exception>
    internal static ulong Read(ReadOnlySpan<byte> data, ref int pos)
    {
        ulong value = 0;
        for (int i = 0; ; i++)
        {
            if (pos >= data.Length)
                throw new SnowedException("Unexpected end of Snowed data in varuint (§3.3)");
            byte b = data[pos++];
            if (i == MaxLength - 1 && b > 0x01)
                throw new SnowedException("varuint overflows 64 bits (§3.3)");
            value |= (ulong)(b & 0x7F) << (7 * i);
            if ((b & 0x80) == 0)
            {
                if (b == 0 && i > 0)
                    throw new SnowedException("Non-minimal varuint encoding (§3.3)");
                return value;
            }
        }
    }
}
