using System.Text;
using Snowed;
using Xunit;

namespace Snowed.Tests;

/// <summary>NFC normalization of object keys (spec §6.1).</summary>
public class KeyNormalizationTests
{
    private static readonly SnowedSerializerOptions NoHeader = new() { SuppressDocumentHeader = true };

    private const string Nfc = "é";        // é, precomposed
    private const string Nfd = "é";       // e + combining acute accent

    // ── Decoding ──────────────────────────────────────────────────────────

    [Fact]
    public void Decode_NfdKey_ExposedAsNfc()
    {
        var obj = (SnowedObject)SnowedSerializer.DeserializeValue(ObjectBytes((Nfd, 1)));
        Assert.Equal(Nfc, Assert.Single(obj.Keys));
        Assert.Equal(1L, ((SnowedInt64)obj[Nfc]).Value);
    }

    public class NfcNamed
    {
        [SnowedPropertyName("café")] public int Cafe { get; set; }
    }

    public class NfdNamed
    {
        [SnowedPropertyName("café")] public int Cafe { get; set; }
    }

    [Fact]
    public void Decode_NfdKey_MatchesNfcPropertyName()
    {
        var options = new SnowedSerializerOptions { UnknownFieldHandling = UnknownFieldHandling.Error };
        var rt = SnowedSerializer.Deserialize<NfcNamed>(ObjectBytes(("café", 7)), options)!;
        Assert.Equal(7, rt.Cafe);
    }

    [Fact]
    public void Decode_NfcKey_MatchesNfdPropertyName()
    {
        var options = new SnowedSerializerOptions { UnknownFieldHandling = UnknownFieldHandling.Error };
        var rt = SnowedSerializer.Deserialize<NfdNamed>(ObjectBytes(("café", 7)), options)!;
        Assert.Equal(7, rt.Cafe);
    }

    [Fact]
    public void Decode_NfdKey_IntoDictionary_IsNfc()
    {
        var dict = SnowedSerializer.Deserialize<Dictionary<string, int>>(ObjectBytes((Nfd, 3)))!;
        Assert.Equal(3, dict[Nfc]);
        Assert.False(dict.ContainsKey(Nfd));
    }

    [Theory]
    [InlineData(DuplicateKeyHandling.FirstWins)]
    [InlineData(DuplicateKeyHandling.LastWins)]
    [InlineData(DuplicateKeyHandling.Error)]
    public void Decode_NfcAndNfdForms_Throws_RegardlessOfDuplicatePolicy(DuplicateKeyHandling handling)
    {
        var options = new SnowedSerializerOptions { DuplicateKeyHandling = handling };
        byte[] bytes = ObjectBytes((Nfc, 1), (Nfd, 2));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes, options));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Dictionary<string, int>>(bytes, options));
        // Order doesn't matter
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(ObjectBytes((Nfd, 1), (Nfc, 2)), options));
    }

    [Fact]
    public void Decode_AsciiKeyAndNonAsciiKeyWithAsciiNfc_Throws()
    {
        // U+212A KELVIN SIGN normalizes to ASCII 'K'
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(ObjectBytes(("K", 1), ("K", 2))));
    }

    [Fact]
    public void Decode_CollisionInNestedObject_Throws()
    {
        byte[] inner = ObjectBytes((Nfc, 1), (Nfd, 2));
        byte[] outer = [0x80, 0x01, (byte)'x', .. inner, 0x00];
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(outer));
    }

    [Fact]
    public void Decode_IdenticalRawDuplicates_FollowDuplicatePolicy()
    {
        byte[] ascii = ObjectBytes(("a", 1), ("a", 2));
        byte[] nfd   = ObjectBytes((Nfd, 1), (Nfd, 2));
        foreach (var bytes in new[] { ascii, nfd })
        {
            var lastWins = (SnowedObject)SnowedSerializer.DeserializeValue(bytes);
            Assert.Equal(2L, ((SnowedInt64)lastWins.Values.Single()).Value);

            var firstWins = (SnowedObject)SnowedSerializer.DeserializeValue(bytes,
                new SnowedSerializerOptions { DuplicateKeyHandling = DuplicateKeyHandling.FirstWins });
            Assert.Equal(1L, ((SnowedInt64)firstWins.Values.Single()).Value);

            Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes,
                new SnowedSerializerOptions { DuplicateKeyHandling = DuplicateKeyHandling.Error }));
        }
    }

    // ── Encoding ──────────────────────────────────────────────────────────

    [Fact]
    public void Encode_NfdKey_WrittenAsNfc()
    {
        var obj = SnowedValue.CreateObject();
        obj[Nfd] = SnowedValue.Create(1L);
        Assert.Equal(ObjectBytes((Nfc, 1)), SnowedSerializer.Encode(obj, NoHeader));
    }

    [Fact]
    public void Encode_NfdPropertyName_WrittenAsNfc()
    {
        byte[] bytes = SnowedSerializer.Serialize(new NfdNamed { Cafe = 7 }, NoHeader);
        Assert.Equal(ObjectBytes(("café", 7)), bytes);
    }

    [Fact]
    public void SnowedObject_StoringNfcAndNfdForms_Throws()
    {
        var obj = SnowedValue.CreateObject();
        obj[Nfc] = SnowedValue.Create(1L);
        Assert.Throws<SnowedException>(() => obj[Nfd] = SnowedValue.Create(2L));
        Assert.Equal(1L, ((SnowedInt64)obj[Nfc]).Value);

        var nfdFirst = SnowedValue.CreateObject();
        nfdFirst[Nfd] = SnowedValue.Create(1L);
        Assert.Throws<SnowedException>(() => nfdFirst[Nfc] = SnowedValue.Create(2L));

        Assert.Throws<SnowedException>(() => SnowedValue.CreateObject(
            [new(Nfc, SnowedValue.Create(1L)), new(Nfd, SnowedValue.Create(2L))]));
    }

    [Fact]
    public void SnowedObject_SameSpellingTwice_Replaces()
    {
        var obj = SnowedValue.CreateObject();
        obj[Nfd] = SnowedValue.Create(1L);
        obj[Nfd] = SnowedValue.Create(2L);
        Assert.Equal(2L, ((SnowedInt64)Assert.Single(obj.Values)).Value);
    }

    [Fact]
    public void SnowedObject_Lookup_NormalizesKey()
    {
        var decoded = (SnowedObject)SnowedSerializer.DeserializeValue(ObjectBytes((Nfc, 1)));
        Assert.Equal(1L, ((SnowedInt64)decoded[Nfd]).Value);
        Assert.True(decoded.TryGetValue(Nfd, out var v));
        Assert.Equal(1L, ((SnowedInt64)v).Value);
        Assert.True(decoded.ContainsKey(Nfd));

        var built = SnowedValue.CreateObject();
        built[Nfd] = SnowedValue.Create(2L);
        Assert.Equal(Nfc, Assert.Single(built.Keys));
        Assert.True(built.ContainsKey(Nfc));
        Assert.Equal(2L, ((SnowedInt64)built[Nfc]).Value);

        Assert.False(built.ContainsKey("a\uD800"));
        Assert.False(built.TryGetValue("a\uD800", out _));
        Assert.Throws<KeyNotFoundException>(() => built["a\uD800"]);
    }

    // Map keys are values, not field names (§5.11.1): no NFC, so spellings that collide as
    // Object keys are distinct map keys and survive a round trip unchanged.
    [Theory]
    [InlineData(Nfc, Nfd)]
    [InlineData("e\u0301\u0323", "e\u0323\u0301")]   // e + acute + dot below, marks in either order
    [InlineData("K", "\u212A")]               // U+212A KELVIN SIGN normalizes to ASCII 'K'
    public void Encode_DictionaryKeysEqualAfterNfc_AreDistinctMapKeys(string first, string second)
    {
        var dict = new Dictionary<string, int> { [first] = 1, [second] = 2 };
        byte[] bytes = SnowedSerializer.Serialize(dict, NoHeader);
        Assert.Equal(0x41, bytes[0]);
        var rt = SnowedSerializer.Deserialize<Dictionary<string, int>>(bytes)!;
        Assert.Equal(2, rt.Count);
        Assert.Equal(1, rt[first]);
        Assert.Equal(2, rt[second]);
    }

    public class CollidingProperties
    {
        [SnowedPropertyName("café")]  public int A { get; set; }
        [SnowedPropertyName("café")] public int B { get; set; }
    }

    [Fact]
    public void Encode_PropertiesCollidingAfterNfc_Throws() =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new CollidingProperties()));

    [Fact]
    public void Encode_KeyLimit_AppliesToNfcForm_Shrinking()
    {
        // 127 × "e"+U+0301 + "a" is 382 bytes raw but 255 bytes in NFC, so it is allowed.
        string raw = string.Concat(Enumerable.Repeat(Nfd, 127)) + "a";
        Assert.True(Encoding.UTF8.GetByteCount(raw) > 255);
        var obj = SnowedValue.CreateObject();
        obj[raw] = SnowedValue.Create(1L);

        byte[] bytes = SnowedSerializer.Encode(obj, NoHeader);
        Assert.Equal(255, bytes[1]);
        var rt = (SnowedObject)SnowedSerializer.DeserializeValue(bytes);
        Assert.Equal(string.Concat(Enumerable.Repeat(Nfc, 127)) + "a", Assert.Single(rt.Keys));
    }

    [Fact]
    public void Encode_KeyLimit_AppliesToNfcForm_Growing()
    {
        // U+0958 (DEVANAGARI LETTER QA) is a composition exclusion: NFC is U+0915 U+093C, 3 → 6 bytes.
        string raw = string.Concat(Enumerable.Repeat("क़", 85));
        Assert.Equal(255, Encoding.UTF8.GetByteCount(raw));
        var obj = SnowedValue.CreateObject();
        obj[raw] = SnowedValue.Create(1L);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(obj));
    }

    [Fact]
    public void Encode_KeyWithLoneSurrogate_Throws()
    {
        var obj = SnowedValue.CreateObject();
        Assert.Throws<SnowedException>(() => obj["a\uD800"] = SnowedValue.Create(1L));
        var dict = new Dictionary<string, int> { ["a\uD800"] = 1 };
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(dict));
    }

    [Fact]
    public void Decode_KeyLongerThan255BytesAfterNfc_Throws()
    {
        // 85 × U+0958 is 255 bytes on the wire but 510 after NFC (§6.1).
        string raw = string.Concat(Enumerable.Repeat("\u0958", 85));
        Assert.Equal(255, Encoding.UTF8.GetByteCount(raw));
        byte[] bytes = ObjectBytes((raw, 1));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Dictionary<string, int>>(bytes));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<NfcNamed>(bytes));
    }

    [Fact]
    public void Decode_KeyShrinkingUnderNfc_Decodes()
    {
        // 85 × "e"+U+0301 is 255 bytes on the wire, 170 after NFC.
        string raw = string.Concat(Enumerable.Repeat(Nfd, 85));
        Assert.Equal(255, Encoding.UTF8.GetByteCount(raw));
        var obj = (SnowedObject)SnowedSerializer.DeserializeValue(ObjectBytes((raw, 1)));
        string key = Assert.Single(obj.Keys);
        Assert.Equal(string.Concat(Enumerable.Repeat(Nfc, 85)), key);
        Assert.Equal(170, Encoding.UTF8.GetByteCount(key));
    }

    [Fact]
    public void Decode_PropertiesCollidingAfterNfc_Throws()
    {
        var ex = Assert.Throws<SnowedException>(() =>
            SnowedSerializer.Deserialize<CollidingProperties>(ObjectBytes(("x", 1))));
        Assert.Contains(nameof(CollidingProperties), ex.Message);
    }

    public class CaseDistinct
    {
        public int Name { get; set; }
        [SnowedPropertyName("name")] public int Lower { get; set; }
    }

    [Fact]
    public void Decode_PropertyMatching_IsCaseSensitive()
    {
        var rt = SnowedSerializer.Deserialize<CaseDistinct>(ObjectBytes(("Name", 1), ("name", 2)))!;
        Assert.Equal(1, rt.Name);
        Assert.Equal(2, rt.Lower);

        var options = new SnowedSerializerOptions { UnknownFieldHandling = UnknownFieldHandling.Error };
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<NfcNamed>(ObjectBytes(("CAFÉ", 7)), options));
        var ignored = SnowedSerializer.Deserialize<NfcNamed>(ObjectBytes(("Café", 7)))!;
        Assert.Equal(0, ignored.Cafe);
    }

    [Fact]
    public void RoundTrip_NonAsciiNfcKeys_Unchanged()
    {
        var dict = new Dictionary<string, int> { ["café"] = 1, ["日本"] = 2, ["plain"] = 3 };
        var rt = SnowedSerializer.Deserialize<Dictionary<string, int>>(SnowedSerializer.Serialize(dict))!;
        Assert.Equal(dict.OrderBy(kv => kv.Key), rt.OrderBy(kv => kv.Key));
    }

    // ── Helpers ───────────────────────────────────────────────────────────

    /// <summary>An Object with Int64 values, keys written exactly as given (no normalization).</summary>
    private static byte[] ObjectBytes(params (string Key, long Value)[] entries)
    {
        var bytes = new List<byte> { 0x80 };
        foreach (var (key, value) in entries)
        {
            byte[] k = Encoding.UTF8.GetBytes(key);
            bytes.Add((byte)k.Length);
            bytes.AddRange(k);
            bytes.Add(0x04);
            bytes.AddRange(BitConverter.GetBytes(value));
        }
        bytes.Add(0x00);
        return bytes.ToArray();
    }
}
