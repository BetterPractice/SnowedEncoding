using Snowed;
using Xunit;

namespace Snowed.Tests;

/// <summary>Key-Value Arrays (0x41): maps vs records (spec §5.11.1).</summary>
public class KeyValueArrayTests
{
    private static readonly SnowedSerializerOptions NoHeader = new() { SuppressDocumentHeader = true };

    private const string Nfc = "é";       // é, precomposed
    private const string Nfd = "é";      // e + combining acute accent

    // ── Dynamic values ────────────────────────────────────────────────────

    [Fact]
    public void Dynamic_RoundTrip_KeepsTypeAndOrder()
    {
        var kva = SnowedValue.CreateKeyValueArray();
        kva.Add(SnowedValue.Create(2L), SnowedValue.Create("two"));
        kva.Add(SnowedValue.Create("1"), SnowedValue.Create(true));
        kva.Add(SnowedValue.Null, SnowedValue.Null);
        var objKey = SnowedValue.CreateObject();
        objKey["id"] = SnowedValue.Create(7L);
        kva.Add(objKey, SnowedValue.Create(new SnowedValue[] { SnowedValue.Create(1.5) }));

        byte[] bytes = SnowedSerializer.Encode(kva, NoHeader);
        Assert.Equal(0x41, bytes[0]);
        var rt = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(bytes));
        Assert.Equal(4, rt.Count);
        Assert.Equal(2L, Assert.IsType<SnowedInt64>(rt[0].Key).Value);
        Assert.Equal("two", Assert.IsType<SnowedString>(rt[0].Value).Value);
        Assert.Equal("1", Assert.IsType<SnowedString>(rt[1].Key).Value);
        Assert.IsType<SnowedNull>(rt[2].Key);
        Assert.Equal(7L, Assert.IsType<SnowedInt64>(Assert.IsType<SnowedObject>(rt[3].Key)["id"]).Value);
        Assert.Equal(bytes, SnowedSerializer.Encode(rt, NoHeader));
    }

    [Fact]
    public void Dynamic_Empty_IsSentinelOnly()
    {
        Assert.Equal(new byte[] { 0x41, 0xFF }, SnowedSerializer.Encode(SnowedValue.CreateKeyValueArray(), NoHeader));
        Assert.Equal(0, Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue([0x41, 0xFF])).Count);
    }

    [Fact]
    public void Dynamic_TryGetValue_ComparesByTypeAndValue()
    {
        var kva = SnowedValue.CreateKeyValueArray(
        [
            new(SnowedValue.Create(1L), SnowedValue.Create("int")),
            new(SnowedValue.Create(1UL), SnowedValue.Create("uint")),
            new(SnowedValue.Create(0.0), SnowedValue.Create("zero")),
        ]);
        Assert.True(kva.TryGetValue(SnowedValue.Create(1UL), out var v));
        Assert.Equal("uint", v.ToString());
        Assert.False(kva.TryGetValue(SnowedValue.Create(-0.0), out _));
        Assert.False(kva.TryGetValue(SnowedValue.Create("1"), out _));
    }

    [Fact]
    public void Dynamic_ToString_ShowsPairs()
    {
        var kva = SnowedValue.CreateKeyValueArray();
        kva.Add(SnowedValue.Create(1L), SnowedValue.Create("one"));
        Assert.Equal("{1 => one}", kva.ToString());
    }

    [Fact]
    public void Dynamic_EncodeDuplicateKeys_Throws()
    {
        var kva = SnowedValue.CreateKeyValueArray();
        kva.Add(SnowedValue.Create("a"), SnowedValue.Create(1L));
        kva.Add(SnowedValue.Create("a"), SnowedValue.Create(2L));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(kva));

        // Structurally equal Objects (built in different key orders) are equal keys.
        var a = SnowedValue.CreateObject(); a["x"] = SnowedValue.Create(1L); a["y"] = SnowedValue.Create(2L);
        var b = SnowedValue.CreateObject(); b["y"] = SnowedValue.Create(2L); b["x"] = SnowedValue.Create(1L);
        var objKeys = SnowedValue.CreateKeyValueArray([new(a, SnowedNull.Instance), new(b, SnowedNull.Instance)]);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(objKeys));
    }

    [Fact]
    public void Dynamic_DistinctKeysThatLookAlike_Encode()
    {
        var kva = SnowedValue.CreateKeyValueArray(
        [
            new(SnowedValue.Create(1L), SnowedNull.Instance),
            new(SnowedValue.Create(1UL), SnowedNull.Instance),
            new(SnowedValue.Create(0.0), SnowedNull.Instance),
            new(SnowedValue.Create(-0.0), SnowedNull.Instance),
            new(SnowedValue.Create(Nfc), SnowedNull.Instance),
            new(SnowedValue.Create(Nfd), SnowedNull.Instance),
        ]);
        var rt = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(SnowedSerializer.Encode(kva)));
        Assert.Equal(6, rt.Count);
        Assert.Equal(Nfd, Assert.IsType<SnowedString>(rt[5].Key).Value);   // not normalized
    }

    [Fact]
    public void Dynamic_EncodeDepth_CountsPairObjects()
    {
        // 62 Arrays + Key-Value Array (63) + pair (64): fits. One more Array: the pair is at 65.
        static SnowedValue Wrap(int arrays)
        {
            var kva = SnowedValue.CreateKeyValueArray();
            kva.Add(SnowedValue.Create(1L), SnowedValue.Create(2L));
            SnowedValue value = kva;
            for (int i = 0; i < arrays; i++) value = SnowedValue.Create([value]);
            return value;
        }
        SnowedSerializer.Encode(Wrap(62));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(Wrap(63)));
        // An empty Key-Value Array has no pair Object, so it is one level.
        SnowedSerializer.Encode(SnowedValue.Create([SnowedValue.CreateKeyValueArray()]),
                                new SnowedSerializerOptions { MaxDepth = 2 });
    }

    [Fact]
    public void Decode_PairWithDuplicateK_Throws()
    {
        // {k: 1, k: 2, v: 3}
        byte[] bytes = [0x41, 0x80, 0x01, (byte)'k', .. Int64(1), 0x01, (byte)'k', .. Int64(2),
                        0x01, (byte)'v', .. Int64(3), 0x00, 0xFF];
        foreach (var handling in Enum.GetValues<DuplicateKeyHandling>())
            Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes,
                new SnowedSerializerOptions { DuplicateKeyHandling = handling }));
    }

    [Fact]
    public void Decode_UnknownArraySubtype_IsPlainArray() =>
        Assert.IsType<SnowedArray>(SnowedSerializer.DeserializeValue([0x42, 0x03, 0xFF]));

    // ── Typed maps: encode ────────────────────────────────────────────────

    [Fact]
    public void Dictionary_IntKeys_MatchesSpecExample()
    {
        var bytes = SnowedSerializer.Serialize(new Dictionary<int, string> { [1] = "one", [2] = "two" });
        Assert.Equal(Convert.FromHexString((
            "FE 01 " +
            "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 91 03 6F 6E 65 00 " +
            "80 01 6B 04 02 00 00 00 00 00 00 00 01 76 91 03 74 77 6F 00 FF").Replace(" ", "")), bytes);
    }

    [Fact]
    public void Dictionary_StringKeys_AreKeyValueArray_WithStringKeyValues()
    {
        var bytes = SnowedSerializer.Serialize(new Dictionary<string, int> { ["a"] = 1 });
        var kva = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(bytes));
        Assert.Equal("a", Assert.IsType<SnowedString>(Assert.Single(kva.Pairs).Key).Value);
    }

    [Fact]
    public void Dictionary_NfdStringKey_IsNotNormalized()
    {
        var rt = Cycle(new Dictionary<string, int> { [Nfd] = 1 });
        Assert.Equal(Nfd, Assert.Single(rt.Keys));
    }

    // ── Typed maps: round trips ───────────────────────────────────────────

    public enum Color { Red, Green, Blue }

    public record class PointKey
    {
        public int X { get; init; }
        public int Y { get; init; }
    }

    [Fact]
    public void Dictionary_IntKeys_RoundTrip()
    {
        var original = new Dictionary<int, string> { [1] = "one", [-5] = "minus five", [int.MaxValue] = "max" };
        Assert.Equal(original, Cycle(original));
    }

    [Fact]
    public void Dictionary_EnumKeys_RoundTrip()
    {
        var original = new Dictionary<Color, int> { [Color.Red] = 1, [Color.Blue] = 3 };
        Assert.Equal(original, Cycle(original));
        var kva = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(original)));
        Assert.Equal("Red", Assert.IsType<SnowedString>(kva[0].Key).Value);
    }

    [Fact]
    public void Dictionary_GuidKeys_RoundTrip()
    {
        var original = new Dictionary<Guid, bool>
        {
            [Guid.Parse("550e8400-e29b-41d4-a716-446655440000")] = true,
            [Guid.Empty] = false,
        };
        Assert.Equal(original, Cycle(original));
        var kva = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(original)));
        Assert.IsType<SnowedUuid>(kva[0].Key);
    }

    [Fact]
    public void Dictionary_RecordKeys_RoundTrip()
    {
        var original = new Dictionary<PointKey, string>
        {
            [new PointKey { X = 1, Y = 2 }] = "a",
            [new PointKey { X = 3, Y = 4 }] = "b",
        };
        var rt = Cycle(original);
        Assert.Equal(original, rt);
        var kva = Assert.IsType<SnowedKeyValueArray>(SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(original)));
        Assert.IsType<SnowedObject>(kva[0].Key);
    }

    public class MapHolder
    {
        public IDictionary<long, string>? Interface { get; set; }
        public IReadOnlyDictionary<string, int>? ReadOnly { get; set; }
        public SortedDictionary<double, string>? Sorted { get; set; }
        public Dictionary<string, Dictionary<int, bool>>? Nested { get; set; }
    }

    [Fact]
    public void MapInterfacesAndNestedMaps_RoundTrip()
    {
        var original = new MapHolder
        {
            Interface = new Dictionary<long, string> { [10] = "ten" },
            ReadOnly = new Dictionary<string, int> { ["x"] = 1 },
            Sorted = new SortedDictionary<double, string> { [2.5] = "b", [-1] = "a" },
            Nested = new() { ["outer"] = new() { [1] = true } },
        };
        var rt = Cycle(original);
        Assert.Equal(original.Interface, rt.Interface);
        Assert.Equal(original.ReadOnly, rt.ReadOnly);
        Assert.Equal(original.Sorted, rt.Sorted);
        Assert.True(rt.Nested!["outer"][1]);
    }

    [Fact]
    public void Enum_RoundTrip_AsName()
    {
        Assert.Equal(Color.Green, Cycle(Color.Green));
        Assert.Equal("Green", Assert.IsType<SnowedString>(SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(Color.Green))).Value);
        Assert.Equal(Color.Blue, SnowedSerializer.Deserialize<Color>(SnowedSerializer.Encode(SnowedValue.Create(2L))));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Color>(SnowedSerializer.Encode(SnowedValue.Create("Purple"))));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Color>(SnowedSerializer.Encode(SnowedValue.Create("1"))));
    }

    // ── Typed maps: decode from an Object ─────────────────────────────────

    public class Person
    {
        public string Name { get; set; } = "";
        public int Age { get; set; }
    }

    [Fact]
    public void Dictionary_FromObject_KeysReadAsStrings()
    {
        var obj = SnowedValue.CreateObject();
        obj["a"] = SnowedValue.Create(1L);
        obj["b"] = SnowedValue.Create(2L);
        var dict = SnowedSerializer.Deserialize<Dictionary<string, long>>(SnowedSerializer.Encode(obj))!;
        Assert.Equal(new Dictionary<string, long> { ["a"] = 1, ["b"] = 2 }, dict);

        var enumKeyed = SnowedValue.CreateObject();
        enumKeyed["Red"] = SnowedValue.Create(1L);
        Assert.Equal(1, SnowedSerializer.Deserialize<Dictionary<Color, int>>(SnowedSerializer.Encode(enumKeyed))![Color.Red]);

        // A record's Object read as a map
        var fields = SnowedSerializer.Deserialize<Dictionary<string, SnowedValue>>(
            SnowedSerializer.Serialize(new Person { Name = "Ann", Age = 3 }))!;
        Assert.Equal("Ann", fields["Name"].ToString());
    }

    [Fact]
    public void Dictionary_FromEmptyObject_IsEmpty_ForAnyKeyType()
    {
        byte[] empty = [0x80, 0x00];
        Assert.Empty(SnowedSerializer.Deserialize<Dictionary<int, string>>(empty)!);
        Assert.Empty(SnowedSerializer.Deserialize<Dictionary<Guid, string>>(empty)!);
        Assert.Empty(SnowedSerializer.Deserialize<IReadOnlyDictionary<PointKey, string>>(empty)!);
    }

    [Fact]
    public void Dictionary_FromObject_KeyTypeNotFromString_Throws()
    {
        var obj = SnowedValue.CreateObject();
        obj["1"] = SnowedValue.Create("one");
        Assert.Throws<SnowedTypeMismatchException>(() =>
            SnowedSerializer.Deserialize<Dictionary<int, string>>(SnowedSerializer.Encode(obj)));
    }

    // ── Typed maps: duplicates by platform equality ───────────────────────

    [Fact]
    public void Dictionary_ZeroAndNegativeZero_IsDuplicate()
    {
        var kva = SnowedValue.CreateKeyValueArray(
        [
            new(SnowedValue.Create(0.0), SnowedValue.Create(1L)),
            new(SnowedValue.Create(-0.0), SnowedValue.Create(2L)),
        ]);
        byte[] bytes = SnowedSerializer.Encode(kva);   // distinct on the wire
        Assert.Equal(2, ((SnowedKeyValueArray)SnowedSerializer.DeserializeValue(bytes)).Count);
        var ex = Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Dictionary<double, long>>(bytes));
        Assert.Contains("Duplicate map key", ex.Message);
    }

    [Fact]
    public void Dictionary_Int64AndUInt64SameValue_IsDuplicate()
    {
        var kva = SnowedValue.CreateKeyValueArray(
        [
            new(SnowedValue.Create(1L), SnowedValue.Create(1L)),
            new(SnowedValue.Create(1UL), SnowedValue.Create(2L)),
        ]);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Dictionary<long, long>>(SnowedSerializer.Encode(kva)));
    }

    [Fact]
    public void Dictionary_NullKey_Throws()
    {
        var kva = SnowedValue.CreateKeyValueArray([new(SnowedNull.Instance, SnowedValue.Create(1L))]);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Dictionary<string, long>>(SnowedSerializer.Encode(kva)));
    }

    // ── Records: decode from a String-keyed Key-Value Array ───────────────

    public class Cafe
    {
        [SnowedPropertyName("café")] public int Value { get; set; }
        public string? Name { get; set; }
    }

    private static byte[] StringKeyed(params (string Key, SnowedValue Value)[] pairs)
    {
        var kva = SnowedValue.CreateKeyValueArray();
        foreach (var (k, v) in pairs) kva.Add(SnowedValue.Create(k), v);
        return SnowedSerializer.Encode(kva);
    }

    [Fact]
    public void Record_FromStringKeyedKeyValueArray()
    {
        var bytes = SnowedSerializer.Serialize(new Dictionary<string, object> { ["Name"] = "Ann", ["Age"] = 30 });
        var p = SnowedSerializer.Deserialize<Person>(bytes)!;
        Assert.Equal("Ann", p.Name);
        Assert.Equal(30, p.Age);
    }

    [Fact]
    public void Record_FromKeyValueArray_NfdKeyMatchesNfcField()
    {
        var options = new SnowedSerializerOptions { UnknownFieldHandling = UnknownFieldHandling.Error };
        var c = SnowedSerializer.Deserialize<Cafe>(StringKeyed(("caf" + Nfd, SnowedValue.Create(7L))), options)!;
        Assert.Equal(7, c.Value);
    }

    [Fact]
    public void Record_FromKeyValueArray_NfcCollision_Throws()
    {
        // Distinct map keys, but the same field name after NFC.
        byte[] bytes = StringKeyed(("caf" + Nfc, SnowedValue.Create(1L)), ("caf" + Nfd, SnowedValue.Create(2L)));
        Assert.Equal(2, ((SnowedKeyValueArray)SnowedSerializer.DeserializeValue(bytes)).Count);
        foreach (var handling in Enum.GetValues<DuplicateKeyHandling>())
            Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Cafe>(bytes,
                new SnowedSerializerOptions { DuplicateKeyHandling = handling }));
    }

    [Fact]
    public void Record_FromKeyValueArray_NonStringKey_Throws()
    {
        var kva = SnowedValue.CreateKeyValueArray([new(SnowedValue.Create(1L), SnowedValue.Create("x"))]);
        var ex = Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Person>(SnowedSerializer.Encode(kva)));
        Assert.Contains("Strings", ex.Message);
    }

    [Fact]
    public void Record_FromKeyValueArray_UnknownKey_FollowsOption()
    {
        byte[] bytes = StringKeyed(("Name", SnowedValue.Create("Ann")), ("Extra", SnowedValue.Create(1L)));
        Assert.Equal("Ann", SnowedSerializer.Deserialize<Person>(bytes)!.Name);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Person>(bytes,
            new SnowedSerializerOptions { UnknownFieldHandling = UnknownFieldHandling.Error }));
    }

    [Fact]
    public void Record_StillEncodesAsObject() =>
        Assert.Equal(0x80, SnowedSerializer.Serialize(new Person(), NoHeader)[0]);

    // ── Helpers ───────────────────────────────────────────────────────────

    private static byte[] Int64(long v) => [0x04, .. BitConverter.GetBytes(v)];

    private static T Cycle<T>(T value) => SnowedSerializer.Deserialize<T>(SnowedSerializer.Serialize(value))!;
}
