using System.Text;
using Snowed.Internal;

namespace Snowed;

/// <summary>
/// The base class for all Snowed value types. Use the static factory methods or
/// typed subclasses to create values. Use pattern matching to inspect them:
/// <code>
/// if (value is SnowedString s) Console.WriteLine(s.Value);
/// </code>
/// </summary>
public abstract class SnowedValue
{
    private protected SnowedValue() { }

    // ── Null ──────────────────────────────────────────────────────────────

    /// <summary>The singleton Null value.</summary>
    public static SnowedNull Null => SnowedNull.Instance;

    // ── Factories ─────────────────────────────────────────────────────────

    public static SnowedBoolean  Create(bool value)           => new(value);
    public static SnowedInt64    Create(long value)           => new(value);
    public static SnowedUInt64   Create(ulong value)          => new(value);
    public static SnowedFloat64  Create(double value)         => new(value);
    public static SnowedDateTime Create(DateTimeOffset value) => new(value);
    public static SnowedBinary   Create(ReadOnlyMemory<byte> value) => new(value);
    public static SnowedBinary   Create(byte[] value)         => new(value);
    public static SnowedString   Create(string value)         => new(value);
    public static SnowedDecimal  Create(decimal value)        => new(value);
    public static SnowedUuid     Create(Guid value)           => new(value);
    public static SnowedArray    Create(IEnumerable<SnowedValue> items) => new(items);
    public static SnowedObject   CreateObject()               => new();
    public static SnowedObject   CreateObject(IEnumerable<KeyValuePair<string, SnowedValue>> pairs) => new(pairs);
    public static SnowedKeyValueArray CreateKeyValueArray()   => new();
    public static SnowedKeyValueArray CreateKeyValueArray(IEnumerable<KeyValuePair<SnowedValue, SnowedValue>> pairs) => new(pairs);

    // Nested class trick — all subclasses are sealed and defined below.
    // They are part of the same namespace, not nested, to keep usage clean.
    internal sealed class Seal { }
}

// ── Null ─────────────────────────────────────────────────────────────────────

public sealed class SnowedNull : SnowedValue
{
    public static readonly SnowedNull Instance = new();
    private SnowedNull() { }
    public override string ToString() => "null";
}

// ── Boolean ──────────────────────────────────────────────────────────────────

public sealed class SnowedBoolean : SnowedValue
{
    public bool Value { get; }
    internal SnowedBoolean(bool value) { Value = value; }
    public override string ToString() => Value ? "true" : "false";
}

// ── Int64 ────────────────────────────────────────────────────────────────────

public sealed class SnowedInt64 : SnowedValue
{
    public long Value { get; }
    internal SnowedInt64(long value) { Value = value; }
    public override string ToString() => Value.ToString();
}

// ── UInt64 ───────────────────────────────────────────────────────────────────

public sealed class SnowedUInt64 : SnowedValue
{
    public ulong Value { get; }
    internal SnowedUInt64(ulong value) { Value = value; }
    public override string ToString() => Value.ToString();
}

// ── Float64 ──────────────────────────────────────────────────────────────────

public sealed class SnowedFloat64 : SnowedValue
{
    public double Value { get; }
    internal SnowedFloat64(double value) { Value = value; }
    public override string ToString() => Value.ToString("R");
}

// ── DateTime ─────────────────────────────────────────────────────────────────

public sealed class SnowedDateTime : SnowedValue
{
    /// <summary>Always UTC.</summary>
    public DateTimeOffset Value { get; }
    internal SnowedDateTime(DateTimeOffset value) { Value = value.ToUniversalTime(); }
    public override string ToString() => Value.ToString("O");
}

// ── Binary ───────────────────────────────────────────────────────────────────

public sealed class SnowedBinary : SnowedValue
{
    public ReadOnlyMemory<byte> Value { get; }
    internal SnowedBinary(ReadOnlyMemory<byte> value) { Value = value; }
    internal SnowedBinary(byte[] value) { Value = value; }
    public override string ToString() => $"<binary {Value.Length} bytes>";
}

// ── String ───────────────────────────────────────────────────────────────────

public sealed class SnowedString : SnowedValue
{
    public string Value { get; }
    internal SnowedString(string value) { Value = value; }
    public override string ToString() => Value;
}

// ── Decimal ──────────────────────────────────────────────────────────────────

/// <summary>
/// A Decimal value (0x92, or 0x12 in the fixed-length form), held as its canonical string (§5.9): plain notation, no exponent,
/// no trailing zeros, no leading zeros, negative zero normalised to <c>"0"</c>.
/// </summary>
/// <remarks>
/// The string holds any valid value, including those from platforms with arbitrary precision
/// (Kotlin <c>BigDecimal</c>, Python <c>Decimal</c>) that <see cref="decimal"/> can't represent.
/// <see cref="ToDecimal"/> converts to <see cref="decimal"/> and throws rather than round when the
/// value doesn't fit exactly (§5.9 "Exact values only"). Use this type for a property that must
/// accept any decimal; a <see cref="decimal"/> property fails to deserialize such values.
/// </remarks>
public sealed class SnowedDecimal : SnowedValue
{
    private const System.Globalization.NumberStyles PlainStyles =
        System.Globalization.NumberStyles.AllowLeadingSign | System.Globalization.NumberStyles.AllowDecimalPoint;

    /// <summary>The canonical decimal string, e.g. <c>"1.5"</c> or <c>"-0.001"</c>.</summary>
    public string Value { get; }

    internal SnowedDecimal(decimal value) { Value = CanonicalDecimalString(value); }

    // Caller guarantees canonical form.
    private SnowedDecimal(string canonical) { Value = canonical; }

    public override string ToString() => Value;

    /// <summary>
    /// Parses plain decimal text (optional <c>-</c>, one or more digits, optionally <c>.</c> and one
    /// or more digits) into canonical form: <c>"001.50"</c> becomes <c>"1.5"</c>, <c>"-0.0"</c> becomes <c>"0"</c>.
    /// </summary>
    /// <exception cref="FormatException">
    /// <paramref name="text"/> is not plain decimal syntax, including <c>"NaN"</c>, <c>"Infinity"</c>
    /// and exponent notation: a Decimal is always a finite number (§5.9).
    /// </exception>
    public static SnowedDecimal Parse(string text)
        => TryParse(text, out var result)
            ? result
            : throw new FormatException($"Not a plain decimal number: '{Truncate(text)}'");

    /// <summary>Like <see cref="Parse"/>, but returns <c>false</c> instead of throwing.</summary>
    public static bool TryParse(string? text, [System.Diagnostics.CodeAnalysis.NotNullWhen(true)] out SnowedDecimal? result)
    {
        string? canonical = text is null ? null : Canonicalize(text);
        result = canonical is null ? null : new SnowedDecimal(canonical);
        return result is not null;
    }

    /// <summary>Converts to <see cref="decimal"/>.</summary>
    /// <exception cref="SnowedException">
    /// The value can't be held exactly by <see cref="decimal"/> (more than 28–29 significant digits,
    /// more than 28 fractional digits, or magnitude above ±7.9×10²⁸). It is never rounded (§5.9).
    /// </exception>
    public decimal ToDecimal()
        => TryGetDecimal(out decimal d)
            ? d
            : throw new SnowedException($"Decimal {Truncate(Value)} can't be represented exactly by System.Decimal; " +
                                        "use SnowedDecimal to read it (§5.9)");

    /// <summary>
    /// Converts to <see cref="decimal"/> when the value fits exactly; returns <c>false</c> if it
    /// would have to be rounded or is out of range.
    /// </summary>
    public bool TryGetDecimal(out decimal value)
    {
        // decimal.TryParse rounds excess digits silently; a round trip back to the canonical
        // string detects that. It fails outright on overflow.
        if (decimal.TryParse(Value, PlainStyles, System.Globalization.CultureInfo.InvariantCulture, out value) &&
            CanonicalDecimalString(value) == Value)
            return true;
        value = default;
        return false;
    }

    /// <summary>
    /// Converts a decimal to the canonical Snowed string form:
    /// invariant period separator, no exponent notation, no trailing zeros.
    /// </summary>
    internal static string CanonicalDecimalString(decimal value)
    {
        if (value == 0m) return "0";
        // "0.############################" — 28 # chars covers the full decimal precision.
        // The # specifier suppresses trailing zeros; the leading 0 ensures "0.5" not ".5".
        return value.ToString("0.############################", System.Globalization.CultureInfo.InvariantCulture);
    }

    /// <summary>
    /// Canonical form of plain decimal text (§5.9), or <c>null</c> if <paramref name="s"/> isn't an
    /// optional <c>-</c>, one or more ASCII digits, and optionally <c>.</c> and one or more digits.
    /// </summary>
    internal static string? Canonicalize(string s)
    {
        bool negative = s.StartsWith('-');
        int i = negative ? 1 : 0;
        int intStart = i;
        while (i < s.Length && char.IsAsciiDigit(s[i])) i++;
        int intEnd = i;
        if (intEnd == intStart) return null;
        int fracStart = intEnd, fracEnd = intEnd;
        if (i < s.Length)
        {
            if (s[i++] != '.') return null;
            fracStart = i;
            while (i < s.Length && char.IsAsciiDigit(s[i])) i++;
            fracEnd = i;
            if (fracEnd == fracStart || i != s.Length) return null;
        }

        while (intStart < intEnd - 1 && s[intStart] == '0') intStart++;      // leading zeros, keep one
        while (fracEnd > fracStart && s[fracEnd - 1] == '0') fracEnd--;      // trailing zeros

        bool isZero = intEnd - intStart == 1 && s[intStart] == '0' && fracEnd == fracStart;
        var sb = new StringBuilder(s.Length);
        if (negative && !isZero) sb.Append('-');                             // -0 → 0
        sb.Append(s, intStart, intEnd - intStart);
        if (fracEnd > fracStart) sb.Append('.').Append(s, fracStart, fracEnd - fracStart);
        return sb.ToString();
    }

    private static string Truncate(string s) => s.Length <= 40 ? s : s[..40] + "…";
}

// ── UUID ─────────────────────────────────────────────────────────────────────

public sealed class SnowedUuid : SnowedValue
{
    public Guid Value { get; }
    internal SnowedUuid(Guid value) { Value = value; }
    public override string ToString() => Value.ToString();

    /// <summary>
    /// Returns the 16 bytes of this UUID in RFC 4122 byte order (big-endian throughout).
    /// .NET's Guid uses a mixed-endian layout; this method corrects for that.
    /// </summary>
    internal byte[] ToRfc4122Bytes()
    {
        byte[] bytes = Value.ToByteArray();   // mixed-endian .NET layout
        Array.Reverse(bytes, 0, 4);           // Data1: LE → BE
        Array.Reverse(bytes, 4, 2);           // Data2: LE → BE
        Array.Reverse(bytes, 6, 2);           // Data3: LE → BE
        // bytes[8..15] (Data4) are already in correct order
        return bytes;
    }

    /// <summary>Creates a SnowedUuid from 16 bytes in RFC 4122 byte order.</summary>
    internal static SnowedUuid FromRfc4122Bytes(ReadOnlySpan<byte> bytes)
    {
        if (bytes.Length != 16) throw new SnowedException($"UUID payload must be exactly 16 bytes, got {bytes.Length}");
        byte[] b = bytes.ToArray();
        Array.Reverse(b, 0, 4);
        Array.Reverse(b, 4, 2);
        Array.Reverse(b, 6, 2);
        return new SnowedUuid(new Guid(b));
    }
}

// ── Array ────────────────────────────────────────────────────────────────────

public sealed class SnowedArray : SnowedValue
{
    public IList<SnowedValue> Items { get; }

    internal SnowedArray() { Items = new List<SnowedValue>(); }
    internal SnowedArray(IEnumerable<SnowedValue> items) { Items = new List<SnowedValue>(items); }

    public void Add(SnowedValue item) => Items.Add(item);
    public SnowedValue this[int index] => Items[index];
    public int Count => Items.Count;
    public override string ToString() => $"[{string.Join(", ", Items)}]";
}

// ── Key-Value Array ──────────────────────────────────────────────────────────

/// <summary>
/// A Key-Value Array (0x41, §5.11.1): a map, held as an ordered list of key/value pairs. Keys are
/// any Snowed values, kept exactly as given: a String key is not NFC-normalized and has no length
/// limit, and an Int64 key stays an Int64.
/// </summary>
/// <remarks>
/// Pairs keep their order, so re-encoding writes them as they were read. Keys must be distinct,
/// compared by Snowed type and value (Float64 and DateTime by bit pattern, Decimal by canonical
/// string, Arrays and Objects element by element). <see cref="Add"/> doesn't check this; encoding a
/// Key-Value Array with two equal keys throws a <see cref="SnowedException"/>, as decoding one does.
/// </remarks>
public sealed class SnowedKeyValueArray : SnowedValue
{
    public IList<KeyValuePair<SnowedValue, SnowedValue>> Pairs { get; }

    internal SnowedKeyValueArray() { Pairs = new List<KeyValuePair<SnowedValue, SnowedValue>>(); }
    internal SnowedKeyValueArray(IEnumerable<KeyValuePair<SnowedValue, SnowedValue>> pairs)
    {
        Pairs = new List<KeyValuePair<SnowedValue, SnowedValue>>(pairs);
    }

    public void Add(SnowedValue key, SnowedValue value) => Pairs.Add(new(key, value));
    public KeyValuePair<SnowedValue, SnowedValue> this[int index] => Pairs[index];
    public int Count => Pairs.Count;

    /// <summary>Finds the value for <paramref name="key"/>, compared by Snowed type and value. Linear time.</summary>
    public bool TryGetValue(SnowedValue key, out SnowedValue value)
    {
        foreach (var pair in Pairs)
        {
            if (SnowedValueEqualityComparer.Instance.Equals(pair.Key, key))
            {
                value = pair.Value;
                return true;
            }
        }
        value = null!;
        return false;
    }

    public override string ToString()
        => $"{{{string.Join(", ", Pairs.Select(p => $"{p.Key} => {p.Value}"))}}}";
}

// ── Object ───────────────────────────────────────────────────────────────────

/// <summary>
/// An Object. Keys are stored in NFC (§6.1) and lookups normalize the key they are given, so
/// <c>"é"</c> written precomposed or as <c>e</c> + U+0301 finds the same entry. Storing a key that
/// equals an existing, differently spelled key after NFC throws a <see cref="SnowedException"/>,
/// so neither value is silently lost. <see cref="Keys"/> and <see cref="Pairs"/> return NFC keys.
/// </summary>
public sealed class SnowedObject : SnowedValue
{
    private readonly Dictionary<string, SnowedValue> _props;   // by NFC key
    // Spelling of each stored key that NFC changed, by its NFC form; null while there are none.
    private Dictionary<string, string>? _rawByNfc;

    internal SnowedObject() { _props = new Dictionary<string, SnowedValue>(); }
    internal SnowedObject(IEnumerable<KeyValuePair<string, SnowedValue>> pairs) : this()
    {
        foreach (var kv in pairs)
        {
            if (ContainsKey(kv.Key) && Raw(KeyNormalization.Normalize(kv.Key)) == kv.Key)
                throw new SnowedException($"Duplicate object key '{kv.Key}'");
            this[kv.Key] = kv.Value;
        }
    }

    /// <exception cref="SnowedException">
    /// On set: the key is not valid Unicode, or it equals a differently spelled key already in
    /// the object after NFC normalization. Setting the same spelling again replaces the value.
    /// </exception>
    public SnowedValue this[string key]
    {
        get => TryGetValue(key, out var value) ? value : throw new KeyNotFoundException($"Object key '{key}' not found");
        set
        {
            string nfc = KeyNormalization.Normalize(key);
            if (_props.ContainsKey(nfc))
            {
                string previous = Raw(nfc);
                if (previous != key) throw KeyNormalization.Collision(previous, key, nfc);
            }
            else if (nfc != key)
            {
                (_rawByNfc ??= new Dictionary<string, string>())[nfc] = key;
            }
            _props[nfc] = value;
        }
    }

    public bool TryGetValue(string key, out SnowedValue value)
    {
        if (LookupKey(key) is { } nfc) return _props.TryGetValue(nfc, out value!);
        value = null!;
        return false;
    }

    public bool ContainsKey(string key)                         => LookupKey(key) is { } nfc && _props.ContainsKey(nfc);
    public ICollection<string> Keys                             => _props.Keys;
    public ICollection<SnowedValue> Values                      => _props.Values;
    public int Count                                            => _props.Count;
    public IEnumerable<KeyValuePair<string, SnowedValue>> Pairs => _props;

    // For the reader, which has already normalized the key and checked it for collisions.
    internal bool ContainsNfcKey(string nfc) => _props.ContainsKey(nfc);
    internal void SetNfcKey(string nfc, SnowedValue value) => _props[nfc] = value;

    private string Raw(string nfc) => _rawByNfc is not null && _rawByNfc.TryGetValue(nfc, out var raw) ? raw : nfc;

    // A key that isn't valid Unicode can't have been stored, so it simply isn't found.
    private static string? LookupKey(string key)
    {
        try { return KeyNormalization.Normalize(key); }
        catch (SnowedException) { return null; }
    }

    public override string ToString()
    {
        var sb = new StringBuilder("{");
        bool first = true;
        foreach (var kv in _props)
        {
            if (!first) sb.Append(", ");
            sb.Append('"').Append(kv.Key).Append("\": ").Append(kv.Value);
            first = false;
        }
        sb.Append('}');
        return sb.ToString();
    }
}
