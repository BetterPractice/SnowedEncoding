using Snowed;
using Snowed.Internal;
using Xunit;

namespace Snowed.Tests;

public class RoundTripTests
{
    // ── Null ──────────────────────────────────────────────────────────────

    [Fact] public void Null_RoundTrips()
    {
        var rt = Decode(SnowedNull.Instance);
        Assert.IsType<SnowedNull>(rt);
    }

    // ── Boolean ───────────────────────────────────────────────────────────

    [Fact] public void BoolFalse_RoundTrips() => AssertRoundTrip(SnowedValue.Create(false));
    [Fact] public void BoolTrue_RoundTrips()  => AssertRoundTrip(SnowedValue.Create(true));

    // ── Int64 ─────────────────────────────────────────────────────────────

    [Theory]
    [InlineData(0L)]
    [InlineData(42L)]
    [InlineData(-1L)]
    [InlineData(long.MinValue)]
    [InlineData(long.MaxValue)]
    public void Int64_RoundTrips(long value) =>
        AssertRoundTrip(SnowedValue.Create(value));

    // ── UInt64 ────────────────────────────────────────────────────────────

    [Theory]
    [InlineData(0UL)]
    [InlineData(ulong.MaxValue)]
    public void UInt64_RoundTrips(ulong value) =>
        AssertRoundTrip(SnowedValue.Create(value));

    [Fact] public void UInt64_AboveInt64Max_RoundTrips() =>
        AssertRoundTrip(SnowedValue.Create((ulong)long.MaxValue + 1));

    // ── Float64 ───────────────────────────────────────────────────────────

    [Fact] public void Float64_RoundTrips()          => AssertRoundTrip(SnowedValue.Create(3.14));
    [Fact] public void Float64_Infinity_RoundTrips() => AssertRoundTrip(SnowedValue.Create(double.PositiveInfinity));
    [Fact] public void Float64_NegInfinity_RoundTrips() => AssertRoundTrip(SnowedValue.Create(double.NegativeInfinity));

    [Fact]
    public void Float64_NaN_RoundTrips()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(double.NaN));
        var rt = (SnowedFloat64)SnowedSerializer.DeserializeValue(bytes);
        Assert.True(double.IsNaN(rt.Value));
    }

    [Fact]
    public void Float64_NegativeZero_RoundTrips()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(-0.0));
        var rt = (SnowedFloat64)SnowedSerializer.DeserializeValue(bytes);
        // -0.0 and 0.0 compare equal but have different bit patterns
        Assert.True(double.IsNegativeInfinity(1.0 / rt.Value));
    }

    // ── DateTime ─────────────────────────────────────────────────────────

    [Fact]
    public void DateTime_RoundTrips()
    {
        var dt = new DateTimeOffset(2024, 1, 15, 12, 0, 0, TimeSpan.Zero);
        var rt = (SnowedDateTime)Decode(SnowedValue.Create(dt));
        Assert.Equal(dt, rt.Value, TimeSpan.FromMilliseconds(1));
    }

    [Fact]
    public void DateTime_Epoch_RoundTrips()
    {
        var epoch = DateTimeOffset.UnixEpoch;
        var rt = (SnowedDateTime)Decode(SnowedValue.Create(epoch));
        Assert.Equal(epoch, rt.Value, TimeSpan.FromMilliseconds(1));
    }

    [Fact]
    public void DateTime_PreEpoch_RoundTrips()
    {
        var dt = new DateTimeOffset(1960, 1, 1, 0, 0, 0, TimeSpan.Zero);
        var rt = (SnowedDateTime)Decode(SnowedValue.Create(dt));
        Assert.Equal(dt, rt.Value, TimeSpan.FromMilliseconds(1));
    }

    [Fact]
    public void DateTime_NonUTC_NormalisedToUTC()
    {
        var dt = new DateTimeOffset(2024, 1, 1, 12, 0, 0, TimeSpan.FromHours(5));
        var rt = (SnowedDateTime)Decode(SnowedValue.Create(dt));
        Assert.Equal(dt.ToUniversalTime(), rt.Value, TimeSpan.FromMilliseconds(1));
    }

    // ── Binary ────────────────────────────────────────────────────────────

    [Fact] public void Binary_Empty_RoundTrips()   => AssertRoundTrip(SnowedValue.Create(Array.Empty<byte>()));
    [Fact] public void Binary_Payload_RoundTrips() => AssertRoundTrip(SnowedValue.Create(new byte[] { 0xDE, 0xAD, 0xBE, 0xEF }));

    // ── String ───────────────────────────────────────────────────────────

    [Fact] public void String_Empty_RoundTrips()   => AssertRoundTrip(SnowedValue.Create(string.Empty));
    [Fact] public void String_ASCII_RoundTrips()   => AssertRoundTrip(SnowedValue.Create("hello"));
    [Fact] public void String_Unicode_RoundTrips() => AssertRoundTrip(SnowedValue.Create("Héllo wörld 🌍"));

    [Fact]
    public void String_UnpairedSurrogate_ThrowsOnEncode()
    {
        // Not [InlineData]: xUnit's theory-data serialization replaces lone surrogates with U+FFFD.
        foreach (string value in new[] { "a\uD800", "\uDC00b", "\uDE00\uD83D" })
        {
            Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(SnowedValue.Create(value)));
            Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new[] { value }));
        }
    }

    // ── Decimal ──────────────────────────────────────────────────────────

    [Fact] public void Decimal_Integer_RoundTrips()    => AssertRoundTrip(SnowedValue.Create(42m));
    [Fact] public void Decimal_Fractional_RoundTrips() => AssertRoundTrip(SnowedValue.Create(3.14159m));
    [Fact] public void Decimal_Negative_RoundTrips()   => AssertRoundTrip(SnowedValue.Create(-99.99m));

    [Fact]
    public void Decimal_ScaleNotPreserved()
    {
        // 1.00 and 1.0 and 1 all encode to "1"
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(1.00m));
        var rt = (SnowedDecimal)SnowedSerializer.DeserializeValue(bytes);
        Assert.Equal("1", rt.Value);
        Assert.Equal(1m, rt.ToDecimal());
    }

    // ── UUID ─────────────────────────────────────────────────────────────

    [Fact]
    public void Uuid_RoundTrips()
    {
        var guid = Guid.NewGuid();
        AssertRoundTrip(SnowedValue.Create(guid));
    }

    [Fact]
    public void Uuid_KnownWireFormat()
    {
        // 550e8400-e29b-41d4-a716-446655440000 in RFC 4122 byte order
        var expected = new byte[]
        {
            0xFE, 0x01,                                      // Document Header, revision 1
            0x93,
            0x10,                                            // varuint length = 16
            0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4,
            0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00
        };
        var guid = Guid.Parse("550e8400-e29b-41d4-a716-446655440000");
        Assert.Equal(expected, SnowedSerializer.Encode(SnowedValue.Create(guid)));
    }

    [Fact]
    public void Uuid_DecodesFromRfc4122Bytes()
    {
        var bytes = new byte[]
        {
            0x93,
            0x10,
            0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4,
            0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00
        };
        var rt = (SnowedUuid)SnowedSerializer.DeserializeValue(bytes);
        Assert.Equal(Guid.Parse("550e8400-e29b-41d4-a716-446655440000"), rt.Value);
    }

    [Fact]
    public void Uuid_InvalidLengthThrows()
    {
        var bytes = new byte[]
        {
            0x93,
            0x04,                                            // length = 4, wrong
            0x01, 0x02, 0x03, 0x04
        };
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes));
    }

    // ── Array ─────────────────────────────────────────────────────────────

    [Fact] public void Array_Empty_RoundTrips() => AssertRoundTrip(new SnowedArray());

    [Fact]
    public void Array_Mixed_RoundTrips()
    {
        var arr = new SnowedArray();
        arr.Add(SnowedNull.Instance);
        arr.Add(SnowedValue.Create(true));
        arr.Add(SnowedValue.Create(7L));
        arr.Add(SnowedValue.Create("x"));
        AssertRoundTrip(arr);
    }

    [Fact]
    public void Array_Nested_RoundTrips()
    {
        var inner = new SnowedArray();
        inner.Add(SnowedValue.Create(1L));
        inner.Add(SnowedValue.Create(2L));
        var outer = new SnowedArray();
        outer.Add(inner);
        outer.Add(new SnowedArray());
        AssertRoundTrip(outer);
    }

    // ── Object ────────────────────────────────────────────────────────────

    [Fact] public void Object_Empty_RoundTrips() => AssertRoundTrip(new SnowedObject());

    [Fact]
    public void Object_Simple_RoundTrips()
    {
        var obj = SnowedValue.CreateObject();
        obj["name"] = SnowedValue.Create("Alice");
        obj["age"]  = SnowedValue.Create(30L);
        AssertRoundTrip(obj);
    }

    [Fact]
    public void Object_MaxLengthKey_RoundTrips()
    {
        var obj = SnowedValue.CreateObject();
        obj[new string('k', 255)] = SnowedNull.Instance;
        AssertRoundTrip(obj);
    }

    [Fact]
    public void Object_KeyTooLong_Throws()
    {
        var obj = SnowedValue.CreateObject();
        obj[new string('k', 256)] = SnowedNull.Instance;
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(obj));
    }

    [Fact]
    public void Object_EmptyKey_Throws()
    {
        var obj = SnowedValue.CreateObject();
        obj[string.Empty] = SnowedNull.Instance;
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(obj));
    }

    // Map keys are values (§5.11.1): the empty string and keys over 255 bytes are fine.
    [Fact]
    public void Dictionary_EmptyAndLongKeys_RoundTrip()
    {
        var original = new Dictionary<string, int> { [""] = 1, [new string('k', 300)] = 2 };
        var rt = Cycle(original);
        Assert.Equal(original, rt);
    }

    // ── Decoder validation ────────────────────────────────────────────────

    [Fact]
    public void TrailingBytes_Throws() =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(new byte[] { 0x00, 0x00 }));

    [Fact]
    public void LengthNearInt32Max_Throws() =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            new byte[] { 0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0x07 }));            // varuint int.MaxValue, no payload

    [Fact]
    public void LengthAboveInt32Max_Throws() =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(
            new byte[] { 0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01 }));   // 2^64 - 1

    [Theory]
    [InlineData("abc")]
    [InlineData("1e5")]
    [InlineData("")]
    [InlineData("-")]
    [InlineData("1.")]
    [InlineData(".5")]
    [InlineData("+1")]
    [InlineData(" 1")]
    [InlineData("1,000")]
    [InlineData("(1)")]
    [InlineData("1.2.3")]
    public void Decimal_NotPlainNotation_Throws(string payload) =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(DecimalBytes(payload)));

    [Fact]
    public void Decimal_NonCanonical_Accepted()
    {
        var value = Assert.IsType<SnowedDecimal>(SnowedSerializer.DeserializeValue(DecimalBytes("1.50")));
        Assert.Equal("1.5", value.Value);
        Assert.Equal(1.5m, value.ToDecimal());
    }

    private static byte[] DecimalBytes(string payload)
    {
        byte[] utf8 = System.Text.Encoding.UTF8.GetBytes(payload);
        Span<byte> len = stackalloc byte[VarUInt.MaxLength];
        return [0x92, .. len[..VarUInt.Encode((ulong)utf8.Length, len)], .. utf8];
    }

    private static byte[] NestedArrays(int depth, params byte[] inner) =>
        Enumerable.Repeat((byte)0x40, depth).Concat(inner).Concat(Enumerable.Repeat((byte)0xFF, depth)).ToArray();

    [Fact]
    public void Depth_ScalarsAtMaxDepth_Decode()
    {
        SnowedValue value = SnowedSerializer.DeserializeValue(NestedArrays(64, 0x03));
        for (int i = 0; i < 64; i++) value = Assert.IsType<SnowedArray>(value)[0];
        Assert.True(Assert.IsType<SnowedBoolean>(value).Value);
    }

    [Fact]
    public void Depth_65NestedContainers_Throws()
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(NestedArrays(65)));
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(NestedArrays(64, 0x80, 0x00)));
    }

    [Fact]
    public void Depth_IsConfigurable()
    {
        var shallow = new SnowedSerializerOptions { MaxDepth = 2 };
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(NestedArrays(3), shallow));
        var deep = new SnowedSerializerOptions { MaxDepth = 100 };
        SnowedSerializer.DeserializeValue(NestedArrays(100), deep);
    }

    // ── Encode depth limit (§7.2) ─────────────────────────────────────────

    /// <summary><paramref name="depth"/> containers, alternating Object and Array, around a scalar.</summary>
    private static SnowedValue NestedValues(int depth)
    {
        SnowedValue value = SnowedValue.Create(true);
        for (int i = 0; i < depth; i++)
        {
            if (i % 2 == 0)
            {
                var obj = SnowedValue.CreateObject();
                obj["x"] = value;
                value = obj;
            }
            else
            {
                value = SnowedValue.Create(new[] { value });
            }
        }
        return value;
    }

    public class DepthNode
    {
        public DepthNode? Child { get; set; }
    }

    private static DepthNode NestedNodes(int depth)
    {
        var node = new DepthNode();
        for (int i = 1; i < depth; i++) node = new DepthNode { Child = node };
        return node;
    }

    /// <summary>
    /// <paramref name="depth"/> levels of Lists and Dictionaries around a scalar. A Dictionary is a
    /// Key-Value Array plus its pair Object, so it takes two levels (§5.11.1).
    /// </summary>
    private static object NestedLists(int depth)
    {
        object value = 1;
        for (int levels = 0, i = 0; levels < depth; i++)
        {
            bool dict = i % 2 == 1 && depth - levels >= 2;
            value = dict ? new Dictionary<string, object> { ["x"] = value } : new List<object> { value };
            levels += dict ? 2 : 1;
        }
        return value;
    }

    /// <summary>A type whose converter emits a pre-built tree, bypassing the reflection walk.</summary>
    public record DeepThing(int Depth);

    private sealed class DeepThingConverter : SnowedConverter<DeepThing>
    {
        public override SnowedValue Write(DeepThing? value, SnowedSerializerOptions options) => NestedValues(value!.Depth);
        public override DeepThing? Read(SnowedValue value, SnowedSerializerOptions options) => throw new NotSupportedException();
    }

    [Fact]
    public void EncodeDepth_64Containers_RoundTrip()
    {
        var value = NestedValues(64);
        Assert.Equal(value.ToString(), SnowedSerializer.DeserializeValue(SnowedSerializer.Encode(value)).ToString());

        SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(NestedNodes(64)));
        SnowedSerializer.DeserializeValue(SnowedSerializer.Serialize(NestedLists(64)));
        var back = SnowedSerializer.Deserialize<DepthNode>(SnowedSerializer.Serialize(NestedNodes(64)))!;
        int levels = 1;
        for (var n = back; n.Child is not null; n = n.Child) levels++;
        Assert.Equal(64, levels);
    }

    [Fact]
    public async Task EncodeDepth_65Containers_Throws()
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(NestedValues(65)));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(NestedNodes(65)));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(NestedLists(65)));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new MemoryStream(), NestedNodes(65)));
        await Assert.ThrowsAsync<SnowedException>(() => SnowedSerializer.SerializeAsync(new MemoryStream(), NestedNodes(65)));
    }

    [Fact]
    public void EncodeDepth_ConverterOutput_IsChecked()
    {
        var opts = new SnowedSerializerOptions();
        opts.Converters.Add(new DeepThingConverter());
        SnowedSerializer.Serialize(new DeepThing(64), opts);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new DeepThing(65), opts));
        // The converter's tree sits inside a POCO's Object, so it gets one level less.
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new List<DeepThing> { new(64) }, opts));
    }

    [Fact]
    public void EncodeDepth_IsConfigurable()
    {
        var shallow = new SnowedSerializerOptions { MaxDepth = 3 };
        SnowedSerializer.Encode(NestedValues(3), shallow);
        SnowedSerializer.Serialize(NestedNodes(3), shallow);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(NestedValues(4), shallow));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(NestedNodes(4), shallow));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(NestedLists(4), shallow));

        var deep = new SnowedSerializerOptions { MaxDepth = 100 };
        SnowedSerializer.DeserializeValue(SnowedSerializer.Encode(NestedValues(100), deep), deep);
        SnowedSerializer.Deserialize<DepthNode>(SnowedSerializer.Serialize(NestedNodes(100), deep), deep);
    }

    [Fact]
    public void EncodeDepth_ScalarsDoNotCount()
    {
        var one = new SnowedSerializerOptions { MaxDepth = 1 };
        SnowedSerializer.Encode(SnowedValue.Create(new SnowedValue[] { SnowedValue.Create(1L), SnowedNull.Instance }), one);
        SnowedSerializer.Serialize(new List<int> { 1, 2 }, one);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(new List<List<int>> { new() }, one));

        var zero = new SnowedSerializerOptions { MaxDepth = 0 };
        SnowedSerializer.Encode(SnowedValue.Create(5L), zero);
        SnowedSerializer.Serialize(5, zero);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Encode(new SnowedArray(), zero));
    }

    [Fact]
    public void EncodeDepth_SelfReference_Throws()
    {
        var node = new DepthNode();
        node.Child = node;
        Assert.Throws<SnowedException>(() => SnowedSerializer.Serialize(node));
    }

    // ── POCO Codable round-trips ──────────────────────────────────────────

    public class SimplePoco
    {
        public string Name    { get; set; } = "";
        public int Count      { get; set; }
        public double Ratio   { get; set; }
        public bool Active    { get; set; }
    }

    [Fact]
    public void Poco_Simple_RoundTrips()
    {
        var original = new SimplePoco { Name = "test", Count = 42, Ratio = 0.5, Active = true };
        var rt = Cycle<SimplePoco>(original);
        Assert.Equal(original.Name,   rt.Name);
        Assert.Equal(original.Count,  rt.Count);
        Assert.Equal(original.Ratio,  rt.Ratio);
        Assert.Equal(original.Active, rt.Active);
    }

    public class WithNullable { public string? Value { get; set; } }

    [Fact]
    public void Poco_NullableNull_RoundTrips()
    {
        var original = new WithNullable { Value = null };
        Assert.Null(Cycle<WithNullable>(original).Value);
    }

    [Fact]
    public void Poco_NullablePresent_RoundTrips()
    {
        var original = new WithNullable { Value = "hello" };
        Assert.Equal("hello", Cycle<WithNullable>(original).Value);
    }

    public class WithBytes { public byte[] Blob { get; set; } = Array.Empty<byte>(); }

    [Fact]
    public void Poco_Bytes_RoundTrips()
    {
        var original = new WithBytes { Blob = new byte[] { 1, 2, 3, 4 } };
        Assert.Equal(original.Blob, Cycle<WithBytes>(original).Blob);
    }

    public class WithDate { public DateTimeOffset Ts { get; set; } }

    [Fact]
    public void Poco_Date_RoundTrips()
    {
        var original = new WithDate { Ts = new DateTimeOffset(2024, 6, 1, 0, 0, 0, TimeSpan.Zero) };
        var rt = Cycle<WithDate>(original);
        Assert.Equal(original.Ts, rt.Ts, TimeSpan.FromMilliseconds(1));
    }

    public class WithDecimalProp { public decimal Price { get; set; } }

    [Fact]
    public void Poco_Decimal_RoundTrips()
    {
        var original = new WithDecimalProp { Price = 19.99m };
        Assert.Equal(original.Price, Cycle<WithDecimalProp>(original).Price);
    }

    public class WithGuid { public Guid Id { get; set; } }

    [Fact]
    public void Poco_Guid_RoundTrips()
    {
        var original = new WithGuid { Id = Guid.NewGuid() };
        Assert.Equal(original.Id, Cycle<WithGuid>(original).Id);
    }

    public class Nested { public Inner Child { get; set; } = new(); public string Label { get; set; } = ""; }
    public class Inner  { public int X { get; set; } }

    [Fact]
    public void Poco_Nested_RoundTrips()
    {
        var original = new Nested { Child = new Inner { X = 7 }, Label = "test" };
        var rt = Cycle<Nested>(original);
        Assert.Equal(original.Child.X, rt.Child.X);
        Assert.Equal(original.Label,   rt.Label);
    }

    [Fact]
    public void List_RoundTrips()
    {
        var original = new List<int> { 1, 2, 3 };
        Assert.Equal(original, Cycle<List<int>>(original));
    }

    [Fact]
    public void Dictionary_RoundTrips()
    {
        var original = new Dictionary<string, int> { ["a"] = 1, ["b"] = 2 };
        var rt = Cycle<Dictionary<string, int>>(original);
        Assert.Equal(original["a"], rt["a"]);
        Assert.Equal(original["b"], rt["b"]);
    }

    // ── Numeric coercion ──────────────────────────────────────────────────

    [Fact]
    public void Int64_DecodesAs_Int32()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(100L));
        Assert.Equal(100, SnowedSerializer.Deserialize<int>(bytes));
    }

    [Fact]
    public void Int64_Overflow_Int32_Throws()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create((long)int.MaxValue + 1));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<int>(bytes));
    }

    [Fact]
    public void Float64_WholeNumber_DecodesAs_Int64()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(7.0));
        Assert.Equal(7L, SnowedSerializer.Deserialize<long>(bytes));
    }

    [Fact]
    public void Float64_Fractional_Throws_WhenDecodedAs_Int64()
    {
        var bytes = SnowedSerializer.Encode(SnowedValue.Create(7.5));
        Assert.Throws<SnowedTypeMismatchException>(() => SnowedSerializer.Deserialize<long>(bytes));
    }

    // ── Wire format spot checks ───────────────────────────────────────────

    [Fact]
    public void Null_WireFormat()
    {
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x00 }, SnowedSerializer.Encode(SnowedNull.Instance));
    }

    [Fact]
    public void BoolFalse_WireFormat()
    {
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x02 }, SnowedSerializer.Encode(SnowedValue.Create(false)));
    }

    [Fact]
    public void BoolTrue_WireFormat()
    {
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x03 }, SnowedSerializer.Encode(SnowedValue.Create(true)));
    }

    [Fact]
    public void Int64_42_WireFormat()
    {
        var expected = new byte[] { 0xFE, 0x01, 0x04, 0x2A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00 };
        Assert.Equal(expected, SnowedSerializer.Encode(SnowedValue.Create(42L)));
    }

    [Fact]
    public void UInt64_Max_WireFormat()
    {
        var expected = new byte[] { 0xFE, 0x01, 0x05, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF };
        Assert.Equal(expected, SnowedSerializer.Encode(SnowedValue.Create(ulong.MaxValue)));
    }

    [Fact]
    public void String_WireFormat()
    {
        var expected = new byte[]
        {
            0xFE, 0x01,                                      // Document Header, revision 1
            0x91,
            0x05,                                            // varuint length = 5
            0x68, 0x65, 0x6C, 0x6C, 0x6F
        };
        Assert.Equal(expected, SnowedSerializer.Encode(SnowedValue.Create("hello")));
    }

    [Fact]
    public void EmptyArray_WireFormat()
    {
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x40, 0xFF }, SnowedSerializer.Encode(new SnowedArray()));
    }

    [Fact]
    public void EmptyObject_WireFormat()
    {
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x80, 0x00 }, SnowedSerializer.Encode(new SnowedObject()));
    }

    // ── Forward compatibility ─────────────────────────────────────────────

    [Fact]
    public void UnknownNullSubtype_ParsedAsNull()
    {
        Assert.IsType<SnowedNull>(SnowedSerializer.DeserializeValue(new byte[] { 0x01 }));
    }

    [Fact]
    public void UnknownIntSubtype_ParsedAsInt64()
    {
        var bytes = new byte[9];
        bytes[0] = 0x06;
        BitConverter.TryWriteBytes(bytes.AsSpan(1), (long)99);
        if (!BitConverter.IsLittleEndian) Array.Reverse(bytes, 1, 8);
        var rt = (SnowedInt64)SnowedSerializer.DeserializeValue(bytes);
        Assert.Equal(99L, rt.Value);
    }

    [Fact]
    public void UnknownBinarySubtype_ParsedAsBinary()
    {
        // 0x14 is unknown, rounds down to fixed-length Binary (0x10)
        var bytes = new byte[] { 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xAB, 0xCD };
        var rt = (SnowedBinary)SnowedSerializer.DeserializeValue(bytes);
        Assert.Equal(new byte[] { 0xAB, 0xCD }, rt.Value.ToArray());

        // 0x95 is unknown, rounds down to varuint Binary (0x90)
        rt = (SnowedBinary)SnowedSerializer.DeserializeValue(new byte[] { 0x95, 0x02, 0xAB, 0xCD });
        Assert.Equal(new byte[] { 0xAB, 0xCD }, rt.Value.ToArray());
    }

    // ── Object termination ────────────────────────────────────────────────

    [Fact]
    public void Object_TerminatedByZeroLengthKey()
    {
        var bytes = new byte[]
        {
            0x80,
            0x01, 0x61,     // key "a"
            0x03,           // Boolean True
            0x00            // zero-length key terminator
        };
        var rt = (SnowedObject)SnowedSerializer.DeserializeValue(bytes);
        Assert.True(((SnowedBoolean)rt["a"]).Value);
        Assert.Equal(1, rt.Count);
    }

    [Fact]
    public void Object_TerminatedBySentinel()
    {
        // Key "b" before the Sentinel is discarded
        var bytes = new byte[]
        {
            0x80,
            0x01, 0x61,     // key "a"
            0x03,           // Boolean True
            0x01, 0x62,     // key "b" — discarded
            0xFF            // Sentinel in value position
        };
        var rt = (SnowedObject)SnowedSerializer.DeserializeValue(bytes);
        Assert.True(((SnowedBoolean)rt["a"]).Value);
        Assert.Equal(1, rt.Count);
    }

    // ── Options: naming policy ────────────────────────────────────────────

    public class CamelPoco { public string FirstName { get; set; } = ""; }

    [Fact]
    public void NamingPolicy_CamelCase_AppliedOnEncode()
    {
        var options = new SnowedSerializerOptions { PropertyNamingPolicy = SnowedNamingPolicy.CamelCase };
        var bytes   = SnowedSerializer.Serialize(new CamelPoco { FirstName = "Ada" }, options);
        var obj     = (SnowedObject)SnowedSerializer.DeserializeValue(bytes, options);
        Assert.True(obj.ContainsKey("firstName"));
        Assert.False(obj.ContainsKey("FirstName"));
    }

    [Fact]
    public void NamingPolicy_CamelCase_AppliedOnDecode()
    {
        var options = new SnowedSerializerOptions { PropertyNamingPolicy = SnowedNamingPolicy.CamelCase };
        var original = new CamelPoco { FirstName = "Ada" };
        var rt = Cycle<CamelPoco>(original, options);
        Assert.Equal("Ada", rt.FirstName);
    }

    // ── Options: custom converter ─────────────────────────────────────────

    public class VersionConverter : SnowedConverter<Version>
    {
        public override SnowedValue Write(Version? v, SnowedSerializerOptions _)
            => v is null ? SnowedNull.Instance : SnowedValue.Create(v.ToString());
        public override Version? Read(SnowedValue value, SnowedSerializerOptions _)
            => value is SnowedString s ? Version.Parse(s.Value) : null;
    }

    public class WithVersion { public Version? ApiVersion { get; set; } }

    [Fact]
    public void CustomConverter_RoundTrips()
    {
        var options = new SnowedSerializerOptions();
        options.Converters.Add(new VersionConverter());
        var original = new WithVersion { ApiVersion = new Version(2, 1, 3) };
        var rt = Cycle<WithVersion>(original, options);
        Assert.Equal(original.ApiVersion, rt.ApiVersion);
    }

    // ── Helpers ───────────────────────────────────────────────────────────

    private static SnowedValue Decode(SnowedValue value)
    {
        var bytes = SnowedSerializer.Encode(value);
        return SnowedSerializer.DeserializeValue(bytes);
    }

    private static void AssertRoundTrip(SnowedValue value)
    {
        var rt = Decode(value);
        AssertDeepEqual(value, rt);
    }

    private static T Cycle<T>(T value, SnowedSerializerOptions? options = null)
    {
        var bytes = SnowedSerializer.Serialize(value, options);
        return SnowedSerializer.Deserialize<T>(bytes, options)!;
    }

    private static void AssertDeepEqual(SnowedValue expected, SnowedValue actual)
    {
        switch (expected, actual)
        {
            case (SnowedNull,      SnowedNull):      break;
            case (SnowedBoolean a, SnowedBoolean b): Assert.Equal(a.Value, b.Value);     break;
            case (SnowedInt64 a,   SnowedInt64 b):   Assert.Equal(a.Value, b.Value);     break;
            case (SnowedUInt64 a,  SnowedUInt64 b):  Assert.Equal(a.Value, b.Value);     break;
            case (SnowedFloat64 a, SnowedFloat64 b): Assert.Equal(a.Value.ToString("R"), b.Value.ToString("R")); break;
            case (SnowedDateTime a,SnowedDateTime b): Assert.Equal(a.Value, b.Value, TimeSpan.FromMilliseconds(1)); break;
            case (SnowedBinary a,  SnowedBinary b):  Assert.Equal(a.Value.ToArray(), b.Value.ToArray()); break;
            case (SnowedString a,  SnowedString b):  Assert.Equal(a.Value, b.Value);     break;
            case (SnowedDecimal a, SnowedDecimal b):  Assert.Equal(a.Value, b.Value);     break;
            case (SnowedUuid a,    SnowedUuid b):    Assert.Equal(a.Value, b.Value);     break;
            case (SnowedArray a,   SnowedArray b):
                Assert.Equal(a.Count, b.Count);
                for (int i = 0; i < a.Count; i++) AssertDeepEqual(a[i], b[i]);
                break;
            case (SnowedObject a,  SnowedObject b):
                Assert.Equal(a.Count, b.Count);
                foreach (var key in a.Keys)
                {
                    Assert.True(b.ContainsKey(key), $"Missing key '{key}'");
                    AssertDeepEqual(a[key], b[key]);
                }
                break;
            default:
                Assert.Fail($"Type mismatch: expected {expected.GetType().Name}, got {actual.GetType().Name}");
                break;
        }
    }
}
