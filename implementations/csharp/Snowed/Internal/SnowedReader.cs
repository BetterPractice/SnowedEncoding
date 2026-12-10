using System.Buffers.Binary;
using System.Text;

namespace Snowed.Internal;

/// <summary>Parses a single Snowed value from a byte array.</summary>
internal sealed class SnowedReader
{
    // Encoding.UTF8 silently substitutes U+FFFD for invalid sequences; the spec (§5.8, §6)
    // requires decoders to reject them, so decode with an encoding that throws instead.
    private static readonly UTF8Encoding StrictUtf8 =
        new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);

    private readonly byte[] _data;
    private int _pos;
    private readonly int _maxDepth;
    private readonly DuplicateKeyHandling _duplicateKeys;
    private int _depth;

    internal SnowedReader(byte[] data, int maxDepth = 64,
                          DuplicateKeyHandling duplicateKeys = DuplicateKeyHandling.LastWins)
    {
        _data    = data;
        _pos     = 0;
        _maxDepth = maxDepth;
        _duplicateKeys = duplicateKeys;
        _depth   = 0;
    }

    /// <summary>
    /// The revision named by the root's Document Header (§7.3), or <c>null</c> if the document had
    /// none. Set by <see cref="ReadRoot"/>.
    /// </summary>
    internal ulong? HeaderRevision { get; private set; }

    /// <summary>
    /// Reads an optional Document Header (§7.3), then the root value, and requires that no bytes
    /// follow it (§7).
    /// </summary>
    internal SnowedValue ReadRoot()
    {
        HeaderRevision = ReadHeader(_data, ref _pos);
        SnowedValue value = ReadValue();
        if (_pos != _data.Length)
            throw Corrupted($"Unexpected trailing bytes after the root value ({_data.Length - _pos} remaining)");
        return value;
    }

    /// <summary>
    /// Reads a Document Header at <paramref name="pos"/> if there is one: 0xFE then a minimal
    /// varuint revision (§7.3). Any revision value is accepted; it never changes how the document
    /// is parsed.
    /// </summary>
    /// <returns>The revision, or <c>null</c> (with <paramref name="pos"/> unchanged) if there is no header.</returns>
    /// <exception cref="SnowedException">The revision is not a well-formed minimal varuint (§3.3).</exception>
    internal static ulong? ReadHeader(ReadOnlySpan<byte> data, ref int pos)
    {
        if (pos >= data.Length || data[pos] != TypeBytes.DocumentHeader) return null;
        pos++;
        return VarUInt.Read(data, ref pos);
    }

    // ── Core parser ───────────────────────────────────────────────────────

    private SnowedValue ReadValue() => ReadValueWithTypeByte(ReadByte());

    private SnowedValue ParseString(byte[] utf8)
    {
        try { return SnowedValue.Create(StrictUtf8.GetString(utf8)); }
        catch (DecoderFallbackException ex) { throw Corrupted("Invalid UTF-8 in String value", ex); }
    }

    private SnowedValue ParseDecimal(byte[] utf8)
    {
        string s;
        try { s = StrictUtf8.GetString(utf8); }
        catch (DecoderFallbackException ex) { throw Corrupted("Invalid UTF-8 in Decimal value", ex); }
        // Kept as the canonical string, so values beyond System.Decimal's precision or range
        // still decode; converting to decimal is exact or fails (§5.9).
        if (!SnowedDecimal.TryParse(s, out var d))
            throw Corrupted($"Invalid Decimal string: '{(s.Length <= 40 ? s : s[..40] + "…")}'");
        return d;
    }

    private SnowedArray ReadArray()
    {
        EnterDepth();
        var arr = new SnowedArray();
        while (true)
        {
            byte next = ReadByte();
            if (next == 0xFF) break;                                    // Sentinel
            arr.Add(ReadValueWithTypeByte(next));
        }
        ExitDepth();
        return arr;
    }

    private SnowedObject ReadObject()
    {
        EnterDepth();
        var obj = new SnowedObject();
        // Raw form of each key that NFC changed, by its NFC form. Stays null for all-ASCII
        // objects, so the common case costs nothing beyond the ASCII scan.
        Dictionary<string, string>? rawByNfc = null;
        while (true)
        {
            byte keyLen = ReadByte();
            if (keyLen == 0x00) break;                                  // zero-length key
            byte[] keyBytes = ReadBytes(keyLen);
            string raw;
            try { raw = StrictUtf8.GetString(keyBytes); }
            catch (DecoderFallbackException ex) { throw Corrupted("Invalid UTF-8 in object key", ex); }
            string key = KeyNormalization.Normalize(raw);               // §6.1
            if (key != raw && Encoding.UTF8.GetByteCount(key) > 255)
                throw Corrupted($"Object key is {Encoding.UTF8.GetByteCount(key)} UTF-8 bytes after NFC normalization; the limit is 255 (§6.1)");

            byte valueTypeByte = ReadByte();
            if (valueTypeByte == 0xFF) break;                           // Sentinel in value position

            SnowedValue val = ReadValueWithTypeByte(valueTypeByte);

            if (obj.ContainsNfcKey(key))
            {
                string previousRaw = rawByNfc is not null && rawByNfc.TryGetValue(key, out var p) ? p : key;
                if (previousRaw != raw)                                 // different bytes, same NFC
                    throw KeyNormalization.Collision(previousRaw, raw, key);
                switch (_duplicateKeys)                                 // identical bytes (§5.12)
                {
                    case DuplicateKeyHandling.FirstWins: continue;
                    case DuplicateKeyHandling.Error:
                        throw Corrupted($"Duplicate object key '{key}'");
                }
            }
            else if (key != raw)                                        // NFC changed it
            {
                (rawByNfc ??= new Dictionary<string, string>())[key] = raw;
            }
            obj.SetNfcKey(key, val);
        }
        ExitDepth();
        return obj;
    }

    /// <summary>
    /// A Key-Value Array (§5.11.1): an Array whose elements are pair Objects with exactly the keys
    /// <c>k</c> and <c>v</c>. Two pairs with equal keys (by Snowed type and value) are an error.
    /// The Array and each pair Object count toward the nesting depth (§7.2).
    /// </summary>
    private SnowedKeyValueArray ReadKeyValueArray()
    {
        EnterDepth();
        var kva = new SnowedKeyValueArray();
        var seen = new HashSet<SnowedValue>(SnowedValueEqualityComparer.Instance);
        while (true)
        {
            byte next = ReadByte();
            if (next == 0xFF) break;                                    // Sentinel
            if (TypeBytes.Classify(next) != TypeBytes.Kind.Object)
            {
                RejectInvalidValueByte(next);                           // reserved, vector-only, header
                throw Corrupted($"Key-Value Array element must be a pair Object, found type byte 0x{next:X2} (§5.11.1)");
            }
            var (key, value) = ReadPair();
            if (!seen.Add(key))
                throw Corrupted($"Duplicate Key-Value Array key {Describe(key)} (§5.11.1)");
            kva.Add(key, value);
        }
        ExitDepth();
        return kva;
    }

    /// <summary>A pair Object's body, after its type byte: keys <c>k</c> and <c>v</c> once each, in either order.</summary>
    private (SnowedValue Key, SnowedValue Value) ReadPair()
    {
        EnterDepth();
        SnowedValue? key = null, value = null;
        while (true)
        {
            byte keyLen = ReadByte();
            if (keyLen == 0x00) break;                                  // zero-length key
            byte name = keyLen == 1 ? ReadByte() : (byte)0;
            if (keyLen != 1 || (name != (byte)'k' && name != (byte)'v'))
                throw Corrupted("Key-Value Array pair Object may only have the keys 'k' and 'v' (§5.11.1)");

            byte valueTypeByte = ReadByte();
            if (valueTypeByte == 0xFF) break;                           // Sentinel in value position
            SnowedValue val = ReadValueWithTypeByte(valueTypeByte);

            if (name == (byte)'k')
            {
                if (key is not null) throw Corrupted("Key-Value Array pair Object has 'k' twice (§5.11.1)");
                key = val;
            }
            else
            {
                if (value is not null) throw Corrupted("Key-Value Array pair Object has 'v' twice (§5.11.1)");
                value = val;
            }
        }
        if (key is null) throw Corrupted("Key-Value Array pair Object has no 'k' (§5.11.1)");
        if (value is null) throw Corrupted("Key-Value Array pair Object has no 'v' (§5.11.1)");
        ExitDepth();
        return (key, value);
    }

    private static string Describe(SnowedValue v)
    {
        string text = v.ToString() ?? "";
        return $"{v.GetType().Name} {(text.Length <= 40 ? text : text[..40] + "…")}";
    }

    // Dispatch on an already-consumed type byte. See TypeBytes for the classification (§4.3–§4.5).
    private SnowedValue ReadValueWithTypeByte(byte typeByte)
    {
        switch (TypeBytes.Classify(typeByte))
        {
            case TypeBytes.Kind.Null:
                if (typeByte == 0x02) return SnowedValue.Create(false);
                if (typeByte == 0x03) return SnowedValue.Create(true);
                return SnowedNull.Instance;

            case TypeBytes.Kind.Int64:
            {
                ulong raw = ReadLE64();
                return typeByte == 0x05 ? SnowedValue.Create(raw) : SnowedValue.Create((long)raw);
            }

            case TypeBytes.Kind.Float64:
            {
                double f = BitConverter.UInt64BitsToDouble(ReadLE64());
                if (typeByte == 0x09) return SnowedValue.Create(DateTimeOffset.UnixEpoch.AddMilliseconds(f));
                return SnowedValue.Create(f);
            }

            case TypeBytes.Kind.FixedBinary:                            // legacy form (§5.7.1)
                return ReadBinaryPayload(TypeBytes.Subtype(typeByte), ReadLE64());

            case TypeBytes.Kind.VarBinary:                              // §5.7
                return ReadBinaryPayload(TypeBytes.Subtype(typeByte), VarUInt.Read(_data, ref _pos));

            case TypeBytes.Kind.Array:
                return typeByte == 0x41 ? ReadKeyValueArray() : ReadArray();  // incl. unknown subtypes

            case TypeBytes.Kind.Object:
                return ReadObject();

            case TypeBytes.Kind.Sentinel:
                throw Corrupted("Unexpected Sentinel (0xFF) in value position");

            default:
                RejectInvalidValueByte(typeByte);
                throw Corrupted($"Invalid type byte 0x{typeByte:X2}");  // unreachable
        }
    }

    /// <summary>
    /// The payload of a Binary-family value. Both forms (0x10–0x3F and 0x90–0xAF) end up here, so
    /// they decode identically (§5.7.1).
    /// </summary>
    /// <param name="subtype">The type byte's offset in its family: 0 Binary, 1 String, 2 Decimal, 3 UUID.</param>
    /// <param name="length">The payload length read from the fixed or varuint length field.</param>
    private SnowedValue ReadBinaryPayload(int subtype, ulong length)
    {
        if (length > (ulong)(_data.Length - _pos))
            throw Corrupted($"Unexpected end of Snowed data (Binary length {length}, {_data.Length - _pos} bytes remaining)");
        byte[] payload = ReadBytes((int)length);
        return subtype switch
        {
            TypeBytes.StringSubtype  => ParseString(payload),
            TypeBytes.DecimalSubtype => ParseDecimal(payload),
            TypeBytes.UuidSubtype    => SnowedUuid.FromRfc4122Bytes(payload),
            _                        => SnowedValue.Create(payload),  // Binary, unknown subtypes, Vector (draft)
        };
    }

    /// <summary>
    /// Throws for a byte that is never a value: reserved (0xB0–0xDF, 0xF0–0xFD), a Vector element
    /// type (0xE0–0xEF), or the Document Header outside the root (0xFE). These never round down (§4.5).
    /// </summary>
    private static void RejectInvalidValueByte(byte typeByte)
    {
        switch (TypeBytes.Classify(typeByte))
        {
            case TypeBytes.Kind.DocumentHeader:
                throw Corrupted("Document Header (0xFE) is only allowed once, before the root value (§7.3)");
            case TypeBytes.Kind.VectorElement:
                throw Corrupted($"Type byte 0x{typeByte:X2} is a Vector element type, not valid as a value (§4.5)");
            case TypeBytes.Kind.Reserved:
                throw Corrupted($"Reserved type byte 0x{typeByte:X2} (§4.5)");
        }
    }

    // ── Primitives ────────────────────────────────────────────────────────

    private byte ReadByte()
    {
        if (_pos >= _data.Length) throw Corrupted("Unexpected end of Snowed data");
        return _data[_pos++];
    }

    private ulong ReadLE64()
    {
        if (_data.Length - _pos < 8) throw Corrupted("Unexpected end of Snowed data");
        ulong val = BinaryPrimitives.ReadUInt64LittleEndian(_data.AsSpan(_pos, 8));
        _pos += 8;
        return val;
    }

    private byte[] ReadBytes(int count)
    {
        if (count < 0 || count > _data.Length - _pos)
            throw Corrupted($"Unexpected end of Snowed data (need {count} bytes)");
        byte[] result = _data[_pos..(_pos + count)];
        _pos += count;
        return result;
    }

    // ── Depth tracking ────────────────────────────────────────────────────

    private void EnterDepth()
    {
        if (++_depth > _maxDepth)
            throw new SnowedException($"Maximum nesting depth {_maxDepth} exceeded");
    }

    private void ExitDepth() => _depth--;

    // ── Error helpers ─────────────────────────────────────────────────────

    private static SnowedException Corrupted(string message, Exception? inner = null)
        => inner is null ? new SnowedException(message) : new SnowedException(message, inner);
}
