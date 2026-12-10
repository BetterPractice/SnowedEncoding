namespace Snowed.Internal;

/// <summary>
/// Classification of type indicator bytes (spec §4.2–§4.5, Appendix A). The reader dispatches on
/// <see cref="Classify"/>; the writer uses the constants.
/// </summary>
internal static class TypeBytes
{
    /// <summary>The layout a type byte selects, or why it isn't a value.</summary>
    internal enum Kind
    {
        /// <summary>0x00–0x03: Null, unknown 0x01, Boolean False and True.</summary>
        Null,
        /// <summary>0x04–0x07: 8-byte integer (Int64, UInt64, unknown subtypes).</summary>
        Int64,
        /// <summary>0x08–0x0F: 8-byte IEEE 754 (Float64, DateTime, unknown subtypes).</summary>
        Float64,
        /// <summary>0x10–0x3F: Binary family with a fixed 8-byte little-endian length (legacy, §5.7.1).</summary>
        FixedBinary,
        /// <summary>0x40–0x7F: Array, Key-Value Array, unknown subtypes.</summary>
        Array,
        /// <summary>0x80–0x8F: Object and unknown subtypes.</summary>
        Object,
        /// <summary>0x90–0xAF: Binary family with a minimal varuint length (§5.7).</summary>
        VarBinary,
        /// <summary>0xB0–0xDF and 0xF0–0xFD: reserved, a decode error wherever a value is expected (§4.5).</summary>
        Reserved,
        /// <summary>0xE0–0xEF: Vector element types, never valid as a value (§4.5).</summary>
        VectorElement,
        /// <summary>0xFE: Document Header, valid only before the root value (§7.3).</summary>
        DocumentHeader,
        /// <summary>0xFF: Sentinel, valid only as a terminator.</summary>
        Sentinel,
    }

    internal const byte FixedBinaryBase = 0x10;
    internal const byte VarBinaryBase   = 0x90;
    internal const byte DocumentHeader  = 0xFE;

    // Offsets within either Binary family: 0x10/0x90 Binary, 0x11/0x91 String, ...
    internal const int BinarySubtype  = 0;
    internal const int StringSubtype  = 1;
    internal const int DecimalSubtype = 2;
    internal const int UuidSubtype    = 3;

    /// <summary>The revision this implementation writes in a Document Header (§7.3: 1 is format 0.4).</summary>
    internal const ulong CurrentRevision = 1;

    internal static Kind Classify(byte b) => b switch
    {
        <= 0x03 => Kind.Null,
        <= 0x07 => Kind.Int64,
        <= 0x0F => Kind.Float64,
        <= 0x3F => Kind.FixedBinary,
        <= 0x7F => Kind.Array,
        <= 0x8F => Kind.Object,
        <= 0xAF => Kind.VarBinary,
        <= 0xDF => Kind.Reserved,
        <= 0xEF => Kind.VectorElement,
        <= 0xFD => Kind.Reserved,
        0xFE    => Kind.DocumentHeader,
        _       => Kind.Sentinel,
    };

    /// <summary>A Binary-family byte's offset from its family base (0 Binary, 1 String, 2 Decimal, 3 UUID, ...).</summary>
    internal static int Subtype(byte b) => b - (b >= VarBinaryBase ? VarBinaryBase : FixedBinaryBase);
}
