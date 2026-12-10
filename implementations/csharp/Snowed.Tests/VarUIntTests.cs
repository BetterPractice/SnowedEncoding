using Snowed;
using Snowed.Internal;
using Xunit;

namespace Snowed.Tests;

/// <summary>Minimal unsigned LEB128 length fields (spec §3.3).</summary>
public class VarUIntTests
{
    public static TheoryData<ulong, byte[]> Boundaries => new()
    {
        { 0UL,            [0x00] },
        { 5UL,            [0x05] },
        { 127UL,          [0x7F] },
        { 128UL,          [0x80, 0x01] },
        { 300UL,          [0xAC, 0x02] },
        { 16383UL,        [0xFF, 0x7F] },
        { 16384UL,        [0x80, 0x80, 0x01] },
        { ulong.MaxValue, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01] },
    };

    [Theory, MemberData(nameof(Boundaries))]
    public void Encode_WritesShortestForm(ulong value, byte[] expected)
    {
        Span<byte> buf = stackalloc byte[VarUInt.MaxLength];
        int n = VarUInt.Encode(value, buf);
        Assert.Equal(expected, buf[..n].ToArray());

        using var ms = new MemoryStream();
        VarUInt.Write(ms, value);
        Assert.Equal(expected, ms.ToArray());
    }

    [Theory, MemberData(nameof(Boundaries))]
    public void Read_DecodesAndAdvances(ulong expected, byte[] encoded)
    {
        byte[] data = [.. encoded, 0xAA];        // trailing byte must not be consumed
        int pos = 0;
        Assert.Equal(expected, VarUInt.Read(data, ref pos));
        Assert.Equal(encoded.Length, pos);
    }

    [Theory]
    [InlineData(new byte[] { 0x80, 0x00 })]                 // 0, padded
    [InlineData(new byte[] { 0x85, 0x00 })]                 // 5, padded
    [InlineData(new byte[] { 0xFF, 0x80, 0x00 })]           // 127, padded twice
    [InlineData(new byte[] { 0x90, 0x00 })]                 // 16, padded (UUID length)
    public void Read_NonMinimal_Throws(byte[] data) => AssertReadThrows(data);

    [Theory]
    [InlineData(new byte[] { 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02 })]        // 10th byte > 0x01
    [InlineData(new byte[] { 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7F })]        // 10th byte > 0x01
    [InlineData(new byte[] { 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x00 })]  // 11 bytes
    [InlineData(new byte[] { 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01 })]  // 11 bytes
    public void Read_Overflow_Throws(byte[] data) => AssertReadThrows(data);

    [Theory]
    [InlineData(new byte[] { })]
    [InlineData(new byte[] { 0x80 })]
    [InlineData(new byte[] { 0xFF, 0xFF })]
    [InlineData(new byte[] { 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF })]
    public void Read_Truncated_Throws(byte[] data) => AssertReadThrows(data);

    private static void AssertReadThrows(byte[] data)
    {
        int pos = 0;
        Assert.Throws<SnowedException>(() => VarUInt.Read(data, ref pos));
    }

    // ── Through the public decoder ────────────────────────────────────────

    [Theory]
    [InlineData(new byte[] { 0x91, 0x85, 0x00, 0x68, 0x65, 0x6C, 0x6C, 0x6F })]   // String, non-minimal length
    [InlineData(new byte[] { 0x90, 0x80, 0x00 })]                                 // Binary, padded zero
    [InlineData(new byte[] { 0x91, 0x80 })]                                       // truncated length
    [InlineData(new byte[] { 0x90, 0x05, 0x01 })]                                 // length exceeds input
    public void Decoder_RejectsBadLengths(byte[] data) =>
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));

    [Fact]
    public void Uuid_PaddedLength_Rejected()
    {
        byte[] data = [0x93, 0x90, 0x00, .. new byte[16]];
        Assert.Throws<SnowedException>(() => SnowedSerializer.DeserializeValue(data));
    }

    [Fact]
    public void Binary_LongPayload_UsesMultiByteLength()
    {
        var payload = new byte[300];
        byte[] encoded = SnowedSerializer.Encode(SnowedValue.Create(payload));
        Assert.Equal(new byte[] { 0xFE, 0x01, 0x90, 0xAC, 0x02 }, encoded[..5]);
        Assert.Equal(5 + 300, encoded.Length);
        var rt = Assert.IsType<SnowedBinary>(SnowedSerializer.DeserializeValue(encoded));
        Assert.Equal(payload, rt.Value.ToArray());
    }
}
