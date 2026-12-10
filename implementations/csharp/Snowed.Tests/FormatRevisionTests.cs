using System.Text;
using Snowed;
using Xunit;

namespace Snowed.Tests;

/// <summary>
/// The two Binary-family forms (spec §5.7, §5.7.1), reserved and vector-only bytes (§4.5), the
/// Document Header (§7.3) and encoding targets (§7.4).
/// </summary>
public class FormatRevisionTests
{
    private static readonly SnowedSerializerOptions NoHeader = new() { SuppressDocumentHeader = true };
    private static readonly SnowedSerializerOptions Target03 = new() { EncodingTarget = SnowedEncodingTarget.Version0_3 };

    private static readonly byte[] UuidBytes = Convert.FromHexString("550E8400E29B41D4A716446655440000");
    private static readonly Guid UuidValue = Guid.Parse("550e8400-e29b-41d4-a716-446655440000");

    /// <summary>A Binary-family value in the fixed-length form (0x10-series, 8-byte LE length).</summary>
    private static byte[] Fixed(byte type, byte[] payload) =>
        [type, .. BitConverter.GetBytes((ulong)payload.Length), .. payload];

    /// <summary>A Binary-family value in the varuint form (0x90-series), for payloads under 128 bytes.</summary>
    private static byte[] Var(byte type, byte[] payload) => [type, (byte)payload.Length, .. payload];

    private static byte[] Utf8(string s) => Encoding.UTF8.GetBytes(s);

    // ── Both Binary-family forms decode identically ───────────────────────

    public static TheoryData<byte[], byte[]> SameValueBothForms => new()
    {
        { Fixed(0x10, [0xDE, 0xAD]),     Var(0x90, [0xDE, 0xAD]) },
        { Fixed(0x10, []),               Var(0x90, []) },
        { Fixed(0x11, Utf8("héllo")),    Var(0x91, Utf8("héllo")) },
        { Fixed(0x12, Utf8("-1.25")),    Var(0x92, Utf8("-1.25")) },
        { Fixed(0x13, UuidBytes),        Var(0x93, UuidBytes) },
        { Fixed(0x14, [0x01]),           Var(0x95, [0x01]) },   // unknown subtypes round down to Binary
        { Fixed(0x3F, [0x01]),           Var(0xAF, [0x01]) },
    };

    [Theory, MemberData(nameof(SameValueBothForms))]
    public void BothForms_DecodeToTheSameValue(byte[] fixedForm, byte[] varForm)
    {
        var a = SnowedSerializer.DeserializeValue(fixedForm);
        var b = SnowedSerializer.DeserializeValue(varForm);
        Assert.Equal(a.GetType(), b.GetType());
        Assert.Equal(a.ToString(), b.ToString());
        if (a is SnowedBinary binA)
            Assert.Equal(binA.Value.ToArray(), ((SnowedBinary)b).Value.ToArray());
    }

    [Theory]
    [InlineData((byte)0x11)]
    [InlineData((byte)0x91)]
    public void BothForms_ValidateStringUtf8(byte type)
    {
        byte[] bad = [0xC3, 0x28];
        byte[] data = type == 0x11 ? Fixed(type, bad) : Var(type, bad);
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));
    }

    [Theory]
    [InlineData((byte)0x12)]
    [InlineData((byte)0x92)]
    public void BothForms_ValidateDecimalSyntax(byte type)
    {
        byte[] bad = Utf8("1e5");
        byte[] data = type == 0x12 ? Fixed(type, bad) : Var(type, bad);
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));
    }

    [Theory]
    [InlineData((byte)0x13, 15)]
    [InlineData((byte)0x13, 17)]
    [InlineData((byte)0x93, 15)]
    [InlineData((byte)0x93, 17)]
    public void BothForms_RequireUuidLength16(byte type, int length)
    {
        byte[] payload = new byte[length];
        byte[] data = type == 0x13 ? Fixed(type, payload) : Var(type, payload);
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));
    }

    [Fact]
    public void FixedForm_LengthBeyondInput_Throws()
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            [0x10, 0x05, 0, 0, 0, 0, 0, 0, 0, 0x01]));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            [0x10, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0x11, 0x02, 0, 0]));   // truncated length
    }

    [Fact]
    public void Vector_IsDraft_DecodesAsBinary()
    {
        // 0x94 (Vector) isn't implemented yet: it rounds down to Binary like any unknown subtype.
        var bin = Assert.IsType<SnowedBinary>(SnowedSerializer.DeserializeValue([0x94, 0x02, 0x08, 0x00]));
        Assert.Equal(new byte[] { 0x08, 0x00 }, bin.Value.ToArray());
    }

    [Fact]
    public void MixedForms_InOneDocument()
    {
        byte[] doc =
        [
            0xFE, 0x01,
            0x40,
            .. Fixed(0x11, Utf8("a")), .. Var(0x91, Utf8("b")),
            .. Fixed(0x13, UuidBytes), .. Var(0x93, UuidBytes),
            0x80, 0x01, (byte)'k', .. Fixed(0x10, [0x07]), 0x01, (byte)'m', .. Var(0x90, [0x07]), 0x00,
            0xFF,
        ];
        var arr = Assert.IsType<SnowedArray>(SnowedSerializer.DeserializeValue(doc));
        Assert.Equal("a", Assert.IsType<SnowedString>(arr[0]).Value);
        Assert.Equal("b", Assert.IsType<SnowedString>(arr[1]).Value);
        Assert.Equal(UuidValue, Assert.IsType<SnowedUuid>(arr[2]).Value);
        Assert.Equal(UuidValue, Assert.IsType<SnowedUuid>(arr[3]).Value);
        var obj = Assert.IsType<SnowedObject>(arr[4]);
        Assert.Equal(new byte[] { 7 }, Assert.IsType<SnowedBinary>(obj["k"]).Value.ToArray());
        Assert.Equal(new byte[] { 7 }, Assert.IsType<SnowedBinary>(obj["m"]).Value.ToArray());
    }

    public class AllBinaryKinds
    {
        public byte[] Blob { get; set; } = [];
        public string Text { get; set; } = "";
        public decimal Amount { get; set; }
        public Guid Id { get; set; }
    }

    private static byte[] AllKindsDocument(bool fixedForm)
    {
        Func<byte, byte[], byte[]> v = fixedForm ? (t, p) => Fixed((byte)(t - 0x80), p) : Var;
        byte[] Key(string k) => [(byte)k.Length, .. Utf8(k)];
        return
        [
            0x80,
            .. Key("Blob"), .. v(0x90, [1, 2, 3]),
            .. Key("Text"), .. v(0x91, Utf8("hi")),
            .. Key("Amount"), .. v(0x92, Utf8("12.5")),
            .. Key("Id"), .. v(0x93, UuidBytes),
            0x00,
        ];
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public void TypedDecoding_AcceptsEachForm(bool fixedForm)
    {
        var poco = SnowedSerializer.Deserialize<AllBinaryKinds>(AllKindsDocument(fixedForm))!;
        Assert.Equal(new byte[] { 1, 2, 3 }, poco.Blob);
        Assert.Equal("hi", poco.Text);
        Assert.Equal(12.5m, poco.Amount);
        Assert.Equal(UuidValue, poco.Id);
    }

    // ── Encoding targets ──────────────────────────────────────────────────

    [Fact]
    public void Target04_IsDefault_WritesHeaderAndVaruintForms()
    {
        Assert.Equal(SnowedEncodingTarget.Version0_4, new SnowedSerializerOptions().EncodingTarget);
        Assert.False(new SnowedSerializerOptions().SuppressDocumentHeader);

        Assert.Equal(new byte[] { 0xFE, 0x01, 0x91, 0x02, 0x68, 0x69 }, SnowedSerializer.Encode(SnowedValue.Create("hi")));
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x90, 0x01, 0x07 }, SnowedSerializer.Serialize(new byte[] { 7 }));
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x92, 0x03, 0x31, 0x2E, 0x35 }, SnowedSerializer.Serialize(1.50m));
        Assert.Equal([0xFE, 0x01, 0x93, 0x10, .. UuidBytes], SnowedSerializer.Serialize(UuidValue));
    }

    [Fact]
    public void Target03_WritesFixedLengthForms_AndNoHeader()
    {
        Assert.Equal(Fixed(0x11, Utf8("hi")), SnowedSerializer.Encode(SnowedValue.Create("hi"), Target03));
        Assert.Equal(Fixed(0x10, [7]), SnowedSerializer.Serialize(new byte[] { 7 }, Target03));
        Assert.Equal(Fixed(0x12, Utf8("1.5")), SnowedSerializer.Serialize(1.50m, Target03));
        Assert.Equal(Fixed(0x13, UuidBytes), SnowedSerializer.Serialize(UuidValue, Target03));
        Assert.Equal(new byte[] { 0x04, 0x2A, 0, 0, 0, 0, 0, 0, 0 }, SnowedSerializer.Serialize(42L, Target03));

        // A whole record, and the header-suppression flag doesn't matter for 0.3.
        var poco = new AllBinaryKinds { Blob = [1, 2, 3], Text = "hi", Amount = 12.5m, Id = UuidValue };
        var both = new SnowedSerializerOptions { EncodingTarget = SnowedEncodingTarget.Version0_3, SuppressDocumentHeader = true };
        byte[] encoded = SnowedSerializer.Serialize(poco, Target03);
        Assert.Equal(encoded, SnowedSerializer.Serialize(poco, both));
        // Keys are written in sorted order, so this is the exact 0.3 document.
        byte[] Key(string k) => [(byte)k.Length, .. Utf8(k)];
        byte[] expected =
        [
            0x80,
            .. Key("Amount"), .. Fixed(0x12, Utf8("12.5")),
            .. Key("Blob"), .. Fixed(0x10, [1, 2, 3]),
            .. Key("Id"), .. Fixed(0x13, UuidBytes),
            .. Key("Text"), .. Fixed(0x11, Utf8("hi")),
            0x00,
        ];
        Assert.Equal(expected, encoded);
        Assert.Equal(poco.Text, SnowedSerializer.Deserialize<AllBinaryKinds>(encoded)!.Text);
    }

    [Fact]
    public void Target03_ExactBytesForNestedDocument()
    {
        var arr = SnowedValue.Create(new SnowedValue[] { SnowedValue.Create("a"), SnowedValue.Create(new byte[] { 9 }) });
        byte[] expected = [0x40, .. Fixed(0x11, Utf8("a")), .. Fixed(0x10, [9]), 0xFF];
        Assert.Equal(expected, SnowedSerializer.Encode(arr, Target03));
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x40, 0x91, 0x01, 0x61, 0x90, 0x01, 0x09, 0xFF }, SnowedSerializer.Encode(arr));
    }

    [Fact]
    public void SuppressDocumentHeader_OmitsHeader_KeepsVaruintForms()
    {
        Assert.Equal(new byte[] { 0x91, 0x02, 0x68, 0x69 }, SnowedSerializer.Encode(SnowedValue.Create("hi"), NoHeader));
        Assert.Equal(new byte[] { 0x00 }, SnowedSerializer.Serialize<object?>(null, NoHeader));
    }

    [Theory]
    [InlineData(2)]
    [InlineData(-1)]
    [InlineData(42)]
    public void InvalidTarget_RejectedWhenSet(int raw)
    {
        var options = new SnowedSerializerOptions();
        var ex = Assert.Throws<ArgumentOutOfRangeException>(() => options.EncodingTarget = (SnowedEncodingTarget)raw);
        Assert.Contains("encoding target", ex.Message);
        Assert.Equal(SnowedEncodingTarget.Version0_4, options.EncodingTarget);   // unchanged, no fallback
    }

    // ── Reserved and vector-only bytes (§4.5) ─────────────────────────────

    public static TheoryData<byte> NeverValues()
    {
        var data = new TheoryData<byte>();
        foreach (byte b in new byte[] { 0xB0, 0xC0, 0xDF, 0xE0, 0xE7, 0xEF, 0xF0, 0xFD })
            data.Add(b);
        return data;
    }

    [Theory, MemberData(nameof(NeverValues))]
    public void ReservedAndVectorOnly_RejectedAtRoot(byte b)
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([b]));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([b, 0x00]));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0xFE, 0x01, b, 0x00]));
    }

    [Theory, MemberData(nameof(NeverValues))]
    public void ReservedAndVectorOnly_RejectedNested(byte b)
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0x40, b, 0xFF]));                  // Array element
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0x80, 0x01, 0x61, b, 0x00]));     // Object value
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0x41, b, 0xFF]));                  // KVA element
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            [0x41, 0x80, 0x01, 0x6B, b, 0x01, 0x76, 0x00, 0x00, 0xFF]));                                         // KVA key
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            [0x41, 0x80, 0x01, 0x6B, 0x00, 0x01, 0x76, b, 0x00, 0xFF]));                                         // KVA value
    }

    public class OnlyName { public string Name { get; set; } = ""; }

    [Theory, MemberData(nameof(NeverValues))]
    public void ReservedAndVectorOnly_RejectedInSkippedUnknownField(byte b)
    {
        // "Extra" has no property and UnknownFieldHandling is Ignore, but the value can't be
        // skipped: its layout is unknown.
        byte[] doc = [0x80, 0x04, .. Utf8("Name"), .. Var(0x91, Utf8("x")), 0x05, .. Utf8("Extra"), b, 0x00, 0x00];
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<OnlyName>(doc));

        byte[] ok = [0x80, 0x04, .. Utf8("Name"), .. Var(0x91, Utf8("x")), 0x05, .. Utf8("Extra"), 0x95, 0x01, 0x00, 0x00];
        Assert.Equal("x", SnowedSerializer.Deserialize<OnlyName>(ok)!.Name);
    }

    [Fact]
    public void ObjectRange_Is80To8F()
    {
        Assert.IsType<SnowedObject>(SnowedSerializer.DeserializeValue([0x8F, 0x00]));
        // 0x90 is varuint Binary now, not an Object subtype.
        Assert.IsType<SnowedBinary>(SnowedSerializer.DeserializeValue([0x90, 0x00]));
        // A Key-Value Array element must be an Object, not a Binary.
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue([0x41, 0x90, 0x00, 0xFF]));
    }

    // ── Document Header (§7.3) ────────────────────────────────────────────

    [Theory]
    [InlineData(new byte[] { 0xFE, 0x00 }, 0UL)]
    [InlineData(new byte[] { 0xFE, 0x01 }, 1UL)]
    [InlineData(new byte[] { 0xFE, 0x02 }, 2UL)]
    [InlineData(new byte[] { 0xFE, 0x80, 0x01 }, 128UL)]
    public void Header_AnyRevisionAccepted(byte[] header, ulong revision)
    {
        byte[] doc = [.. header, 0x91, 0x01, 0x61];
        Assert.Equal("a", Assert.IsType<SnowedString>(SnowedSerializer.DeserializeValue(doc)).Value);
        Assert.Equal("a", SnowedSerializer.Deserialize<string>(doc));
        Assert.Equal(revision, SnowedSerializer.ReadDocumentRevision(doc));
    }

    [Fact]
    public void ReadDocumentRevision_NoHeader_IsNull()
    {
        Assert.Null(SnowedSerializer.ReadDocumentRevision([]));
        Assert.Null(SnowedSerializer.ReadDocumentRevision([0x00]));
        Assert.Null(SnowedSerializer.ReadDocumentRevision(SnowedSerializer.Encode(SnowedValue.Create(1L), Target03)));
        Assert.Equal(1UL, SnowedSerializer.ReadDocumentRevision(SnowedSerializer.Encode(SnowedValue.Create(1L))));
        Assert.Throws<SnowedException>(() => SnowedSerializer.ReadDocumentRevision([0xFE, 0x81, 0x00]));
    }

    [Theory]
    [InlineData(new byte[] { 0xFE, 0x81, 0x00, 0x00 })]                 // non-minimal revision
    [InlineData(new byte[] { 0xFE, 0x80 })]                             // truncated revision
    [InlineData(new byte[] { 0xFE })]                                   // no revision
    [InlineData(new byte[] { 0xFE, 0x01 })]                             // no root value
    [InlineData(new byte[] { 0xFE, 0x01, 0xFE, 0x01, 0x00 })]           // second header
    [InlineData(new byte[] { 0xFE, 0x01, 0x00, 0xFE, 0x01 })]           // header after the root (trailing bytes)
    [InlineData(new byte[] { 0x40, 0xFE, 0x01, 0x00, 0xFF })]           // Array element
    [InlineData(new byte[] { 0x80, 0x01, 0x61, 0xFE, 0x01, 0x00, 0x00 })]  // Object value
    [InlineData(new byte[] { 0x41, 0xFE, 0x01, 0xFF })]                 // KVA element
    [InlineData(new byte[] { 0x41, 0x80, 0x01, 0x6B, 0xFE, 0x01, 0x00, 0x01, 0x76, 0x00, 0x00, 0xFF })]  // KVA key
    public void Header_InvalidPlacementOrForm_Throws(byte[] data) =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));

    [Theory]
    [InlineData(0x90)]
    [InlineData(0xC0)]
    [InlineData(0xE0)]
    [InlineData(0xFE)]
    [InlineData(0xFF)]
    public void KeyLengthPosition_HighBytesAreLengths(int length)
    {
        string key = new('k', length);
        byte[] doc = [0xFE, 0x01, 0x80, (byte)length, .. Utf8(key), 0x03, 0x00];
        var obj = Assert.IsType<SnowedObject>(SnowedSerializer.DeserializeValue(doc));
        Assert.Equal(SnowedValue.Create(true).ToString(), obj[key].ToString());
        Assert.Equal(doc, SnowedSerializer.Encode(obj));
    }

    // ── One header per document ───────────────────────────────────────────

    /// <summary>A converter that runs the whole serializer for its value, as a lazy one might.</summary>
    private sealed class RoundTripConverter : SnowedConverter<OnlyName>
    {
        public override SnowedValue Write(OnlyName? value, SnowedSerializerOptions options)
        {
            var inner = new SnowedSerializerOptions();   // header on: the tree carries no header either way
            return SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(new Dictionary<string, string> { ["n"] = value!.Name }, inner));
        }

        public override OnlyName? Read(SnowedValue value, SnowedSerializerOptions options) =>
            new() { Name = ((SnowedString)((SnowedKeyValueArray)value).Pairs.Single().Value).Value };
    }

    [Fact]
    public void NestedAndCustomEncodePaths_WriteOneHeader()
    {
        var options = new SnowedSerializerOptions();
        options.Converters.Add(new RoundTripConverter());
        var list = new List<OnlyName> { new() { Name = "a" }, new() { Name = "b" } };
        byte[] encoded = SnowedSerializer.Serialize(list, options);

        Assert.Equal(new byte[] { 0xFE, 0x01, 0x40 }, encoded[..3]);
        // No key or payload here contains 0xFE, so every 0xFE would be a header.
        Assert.Equal(1, encoded.Count(b => b == 0xFE));
        var back = SnowedSerializer.Deserialize<List<OnlyName>>(encoded, options)!;
        Assert.Equal(["a", "b"], back.Select(n => n.Name));

        // A SnowedValue property, or a SnowedValue root, is written as a value with no header of its own.
        var tree = SnowedSerializer.DeserializeValue(SnowedSerializer.Encode(SnowedValue.Create("x")));
        byte[] wrapped = SnowedSerializer.Serialize(new { Inner = tree, Again = tree });
        Assert.Equal(1, wrapped.Count(b => b == 0xFE));
        Assert.Equal(1, SnowedSerializer.Serialize(tree).Count(b => b == 0xFE));
    }

    [Fact]
    public async Task Streaming_EachTopLevelValueGetsItsOwnHeader()
    {
        using var stream = new MemoryStream();
        SnowedSerializer.Serialize(stream, "a");
        SnowedSerializer.Serialize(stream, 7L);
        await SnowedSerializer.SerializeAsync(stream, new byte[] { 1 });
        byte[] all = stream.ToArray();

        byte[] first  = [0xFE, 0x01, 0x91, 0x01, 0x61];
        byte[] second = [0xFE, 0x01, 0x04, 7, 0, 0, 0, 0, 0, 0, 0];
        byte[] third  = [0xFE, 0x01, 0x90, 0x01, 0x01];
        Assert.Equal((byte[])[.. first, .. second, .. third], all);

        Assert.Equal("a", SnowedSerializer.Deserialize<string>(first));
        Assert.Equal(7L, SnowedSerializer.Deserialize<long>(second));
        Assert.Equal(new byte[] { 1 }, await SnowedSerializer.DeserializeAsync<byte[]>(new MemoryStream(third)));

        // A whole-buffer decode reads one document: the next value's header is trailing bytes (§7).
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(all));
    }
}
