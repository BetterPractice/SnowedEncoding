using Snowed;
using Xunit;

namespace Snowed.Tests;

/// <summary>
/// Object is 0x80–0x8F; type bytes 0x90–0xFE are reserved and a decode error wherever a value
/// is expected (spec §4.3–§4.5). Key-length position is unaffected.
/// </summary>
public class ReservedTypeByteTests
{
    public class Poco { public long A { get; set; } }

    // ── Object subtypes still round down ──────────────────────────────────

    [Theory]
    [InlineData(0x81)]
    [InlineData(0x8F)]
    public void UnknownObjectSubtype_ParsedAsObject(byte typeByte)
    {
        var obj = Assert.IsType<SnowedObject>(SnowedSerializer.DeserializeValue([typeByte, 0x01, (byte)'a', 0x03, 0x00]));
        Assert.True(Assert.IsType<SnowedBoolean>(obj["a"]).Value);
    }

    [Fact]
    public void UnknownObjectSubtype_Empty_ParsedAsObject() =>
        Assert.Equal(0, Assert.IsType<SnowedObject>(SnowedSerializer.DeserializeValue([0x8F, 0x00])).Count);

    // ── Reserved bytes in every value position ────────────────────────────

    public static TheoryData<byte> Reserved => new() { 0x90, 0xC0, 0xFE };

    [Theory, MemberData(nameof(Reserved))]
    public void Root_Throws(byte b) => AssertReserved([b, 0x00]);

    [Theory, MemberData(nameof(Reserved))]
    public void ArrayElement_Throws(byte b) => AssertReserved([0x40, b, 0x00, 0xFF]);

    [Theory, MemberData(nameof(Reserved))]
    public void ObjectValue_Throws(byte b) => AssertReserved([0x80, 0x01, (byte)'a', b, 0x00, 0x00]);

    [Theory, MemberData(nameof(Reserved))]
    public void KeyValueArrayKey_Throws(byte b) =>
        AssertReserved([0x41, 0x80, 0x01, (byte)'k', b, 0x00, 0x01, (byte)'v', 0x00, 0x00, 0xFF]);

    [Theory, MemberData(nameof(Reserved))]
    public void KeyValueArrayValue_Throws(byte b) =>
        AssertReserved([0x41, 0x80, 0x01, (byte)'k', 0x00, 0x01, (byte)'v', b, 0x00, 0x00, 0xFF]);

    [Theory, MemberData(nameof(Reserved))]
    public void KeyValueArrayElement_Throws(byte b) =>
        AssertReserved([0x41, b, 0x01, (byte)'k', 0x00, 0x01, (byte)'v', 0x00, 0x00, 0xFF]);

    [Theory, MemberData(nameof(Reserved))]
    public void TypedDecoder_UnknownField_Throws(byte b)
    {
        // "x" isn't a property of Poco and would be ignored, but its value can't be parsed.
        byte[] bytes = [0x80, 0x01, (byte)'A', 0x04, 1, 0, 0, 0, 0, 0, 0, 0,
                        0x01, (byte)'x', b, 0x00, 0x00];
        var ex = Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<Poco>(bytes));
        Assert.Contains("eserved", ex.Message);
    }

    [Fact]
    public void TypedDecoder_KnownFieldsStillDecode() =>
        Assert.Equal(1L, SnowedSerializer.Deserialize<Poco>(
            [0x80, 0x01, (byte)'A', 0x04, 1, 0, 0, 0, 0, 0, 0, 0, 0x00])!.A);

    // ── Key-length position is unaffected ─────────────────────────────────

    [Fact]
    public void KeyLength_InReservedRange_Decodes()
    {
        string key = new('k', 0xC0);                                    // 192-byte key
        byte[] bytes = [0x80, 0xC0, .. System.Text.Encoding.ASCII.GetBytes(key), 0x03, 0x00];
        var obj = Assert.IsType<SnowedObject>(SnowedSerializer.DeserializeValue(bytes));
        Assert.True(Assert.IsType<SnowedBoolean>(obj[key]).Value);
        Assert.Equal(bytes, SnowedSerializer.Encode(obj));
    }

    private static void AssertReserved(byte[] bytes)
    {
        var ex = Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(bytes));
        Assert.Contains("eserved", ex.Message);
    }
}
