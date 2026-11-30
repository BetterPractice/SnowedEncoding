namespace Snowed.Internal;

/// <summary>
/// Compares <see cref="SnowedValue"/>s by Snowed type and value, as Key-Value Array keys are
/// compared for duplicates (§5.11.1): Float64 and DateTime by bit pattern, Decimal by canonical
/// string, Arrays and Key-Value Arrays element by element in order, Objects by key set (keys are
/// already NFC) and the value under each key. Int64 and UInt64 are different types, so
/// Int64 <c>1</c> and UInt64 <c>1</c> are different keys.
/// </summary>
internal sealed class SnowedValueEqualityComparer : IEqualityComparer<SnowedValue>
{
    internal static readonly SnowedValueEqualityComparer Instance = new();

    private SnowedValueEqualityComparer() { }

    public bool Equals(SnowedValue? x, SnowedValue? y)
    {
        if (ReferenceEquals(x, y)) return true;
        if (x is null || y is null) return false;
        return (x, y) switch
        {
            (SnowedNull, SnowedNull)                 => true,
            (SnowedBoolean a, SnowedBoolean b)       => a.Value == b.Value,
            (SnowedInt64 a, SnowedInt64 b)           => a.Value == b.Value,
            (SnowedUInt64 a, SnowedUInt64 b)         => a.Value == b.Value,
            (SnowedFloat64 a, SnowedFloat64 b)       => Bits(a.Value) == Bits(b.Value),
            (SnowedDateTime a, SnowedDateTime b)     => Bits(Millis(a)) == Bits(Millis(b)),
            (SnowedBinary a, SnowedBinary b)         => a.Value.Span.SequenceEqual(b.Value.Span),
            (SnowedString a, SnowedString b)         => string.Equals(a.Value, b.Value, StringComparison.Ordinal),
            (SnowedDecimal a, SnowedDecimal b)       => a.Value == b.Value,
            (SnowedUuid a, SnowedUuid b)             => a.Value == b.Value,
            (SnowedArray a, SnowedArray b)           => ArrayEquals(a, b),
            (SnowedKeyValueArray a, SnowedKeyValueArray b) => KeyValueArrayEquals(a, b),
            (SnowedObject a, SnowedObject b)         => ObjectEquals(a, b),
            _                                        => false,
        };
    }

    public int GetHashCode(SnowedValue value) => value switch
    {
        SnowedNull            => 0,
        SnowedBoolean b       => HashCode.Combine(1, b.Value),
        SnowedInt64 i         => HashCode.Combine(2, i.Value),
        SnowedUInt64 u        => HashCode.Combine(3, u.Value),
        SnowedFloat64 f       => HashCode.Combine(4, Bits(f.Value)),
        SnowedDateTime d      => HashCode.Combine(5, Bits(Millis(d))),
        SnowedBinary bin      => BinaryHash(6, bin.Value.Span),
        SnowedString s        => HashCode.Combine(7, StringComparer.Ordinal.GetHashCode(s.Value)),
        SnowedDecimal dec     => HashCode.Combine(8, StringComparer.Ordinal.GetHashCode(dec.Value)),
        SnowedUuid g          => HashCode.Combine(9, g.Value),
        SnowedArray arr       => ArrayHash(arr),
        SnowedKeyValueArray k => KeyValueArrayHash(k),
        SnowedObject obj      => ObjectHash(obj),
        _                     => value.GetHashCode(),
    };

    private static ulong Bits(double d) => BitConverter.DoubleToUInt64Bits(d);

    // The same conversion the writer uses, so equal here means equal on the wire.
    private static double Millis(SnowedDateTime d) => (d.Value - DateTimeOffset.UnixEpoch).TotalMilliseconds;

    private bool ArrayEquals(SnowedArray a, SnowedArray b)
    {
        if (a.Count != b.Count) return false;
        for (int i = 0; i < a.Count; i++)
            if (!Equals(a[i], b[i])) return false;
        return true;
    }

    private bool KeyValueArrayEquals(SnowedKeyValueArray a, SnowedKeyValueArray b)
    {
        if (a.Count != b.Count) return false;
        for (int i = 0; i < a.Count; i++)
            if (!Equals(a[i].Key, b[i].Key) || !Equals(a[i].Value, b[i].Value)) return false;
        return true;
    }

    private bool ObjectEquals(SnowedObject a, SnowedObject b)
    {
        if (a.Count != b.Count) return false;
        foreach (var kv in a.Pairs)
            if (!b.TryGetValue(kv.Key, out var other) || !Equals(kv.Value, other)) return false;
        return true;
    }

    private static int BinaryHash(int tag, ReadOnlySpan<byte> bytes)
    {
        var h = new HashCode();
        h.Add(tag);
        h.AddBytes(bytes);
        return h.ToHashCode();
    }

    private int ArrayHash(SnowedArray arr)
    {
        var h = new HashCode();
        h.Add(10);
        foreach (var item in arr.Items) h.Add(GetHashCode(item));
        return h.ToHashCode();
    }

    private int KeyValueArrayHash(SnowedKeyValueArray kva)
    {
        var h = new HashCode();
        h.Add(11);
        foreach (var pair in kva.Pairs)
        {
            h.Add(GetHashCode(pair.Key));
            h.Add(GetHashCode(pair.Value));
        }
        return h.ToHashCode();
    }

    // Order-independent: Object key order isn't significant (§5.12).
    private int ObjectHash(SnowedObject obj)
    {
        int sum = 0;
        foreach (var kv in obj.Pairs)
            sum += HashCode.Combine(StringComparer.Ordinal.GetHashCode(kv.Key), GetHashCode(kv.Value));
        return HashCode.Combine(12, obj.Count, sum);
    }
}
