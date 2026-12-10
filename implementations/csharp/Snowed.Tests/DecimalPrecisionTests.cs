using System.Text;
using Snowed;
using Snowed.Internal;
using Xunit;

namespace Snowed.Tests;

/// <summary>Decimal finiteness, canonical text and exact conversion (spec §5.9).</summary>
public class DecimalPrecisionTests
{
    private static readonly SnowedSerializerOptions NoHeader = new() { SuppressDocumentHeader = true };

    public static TheoryData<string> BeyondSystemDecimal => new()
    {
        "123456789012345678901234567890",                         // 30 digits
        "1234567890123456789012345.678901234567890123456789",     // 50 digits
        "-12345678901234567890123456789012345678901234567890",    // 50 digits
        "1" + new string('0', 40),                                // 1e40, above ±7.9e28
        "79228162514264337593543950336",                          // decimal.MaxValue + 1
        "0.00000000000000000000000000001",                        // 29 fractional digits, max scale is 28
        "1.00000000000000000000000000001",                        // 30 significant digits
    };

    // ── Decoding exact values ─────────────────────────────────────────────

    [Theory, MemberData(nameof(BeyondSystemDecimal))]
    public void Decode_BeyondSystemDecimal_KeptExactlyAsSnowedDecimal(string text)
    {
        var d = Assert.IsType<SnowedDecimal>(SnowedSerializer.DeserializeValue(DecimalBytes(text)));
        Assert.Equal(text, d.Value);
        Assert.False(d.TryGetDecimal(out _));
        Assert.Throws<SnowedException>(() => d.ToDecimal());
    }

    [Theory, MemberData(nameof(BeyondSystemDecimal))]
    public void Deserialize_BeyondSystemDecimal_IntoDecimal_Throws(string text)
    {
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<decimal>(DecimalBytes(text)));
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<decimal?>(DecimalBytes(text)));
    }

    public class DecimalHolder { public decimal Amount { get; set; } }
    public class SnowedDecimalHolder { public SnowedDecimal? Amount { get; set; } }

    [Theory, MemberData(nameof(BeyondSystemDecimal))]
    public void Deserialize_BeyondSystemDecimal_IntoPocoProperty(string text)
    {
        byte[] bytes = ObjectWithDecimal("Amount", text);
        Assert.Throws<SnowedException>(() => SnowedSerializer.Deserialize<DecimalHolder>(bytes));

        var holder = SnowedSerializer.Deserialize<SnowedDecimalHolder>(bytes)!;
        Assert.Equal(text, holder.Amount!.Value);

        // and it re-encodes byte-for-byte
        Assert.Equal(bytes, SnowedSerializer.Serialize(holder, NoHeader));
    }

    [Theory]
    [InlineData("79228162514264337593543950335")]               // decimal.MaxValue
    [InlineData("-79228162514264337593543950335")]              // decimal.MinValue
    [InlineData("0.0000000000000000000000000001")]              // smallest positive, scale 28
    [InlineData("1.0000000000000000000000000001")]              // 29 significant digits
    [InlineData("3.14159")]
    public void Deserialize_WithinSystemDecimal_IsExact(string text)
    {
        decimal d = SnowedSerializer.Deserialize<decimal>(DecimalBytes(text));
        Assert.Equal(text, d.ToString(System.Globalization.CultureInfo.InvariantCulture));
        Assert.Equal(DecimalBytes(text), SnowedSerializer.Serialize(d, NoHeader));
    }

    [Fact]
    public void Deserialize_NonCanonicalWithinRange_IntoDecimal()
    {
        Assert.Equal(1.5m, SnowedSerializer.Deserialize<decimal>(DecimalBytes("001.500")));
    }

    // ── Finite, canonical text on encode ──────────────────────────────────

    [Theory]
    [InlineData("NaN")]
    [InlineData("nan")]
    [InlineData("sNaN")]
    [InlineData("Infinity")]
    [InlineData("-Infinity")]
    [InlineData("∞")]
    [InlineData("abc")]
    [InlineData("1e5")]
    [InlineData("")]
    [InlineData("-")]
    [InlineData("1.")]
    [InlineData(".5")]
    [InlineData("+1")]
    [InlineData(" 1")]
    [InlineData("١")]                                     // Arabic-Indic digit one
    public void Parse_NotFinitePlainDecimal_Throws(string text)
    {
        Assert.Throws<FormatException>(() => SnowedDecimal.Parse(text));
        Assert.False(SnowedDecimal.TryParse(text, out var result));
        Assert.Null(result);
    }

    [Theory]
    [InlineData("1", "1")]
    [InlineData("001.50", "1.5")]
    [InlineData("-0", "0")]
    [InlineData("-0.000", "0")]
    [InlineData("0.0010", "0.001")]
    [InlineData("-000123.4500", "-123.45")]
    [InlineData("100", "100")]
    [InlineData("123456789012345678901234567890.000", "123456789012345678901234567890")]
    public void Parse_Canonicalizes(string text, string canonical)
    {
        var d = SnowedDecimal.Parse(text);
        Assert.Equal(canonical, d.Value);
        Assert.Equal(DecimalBytes(canonical), SnowedSerializer.Encode(d, NoHeader));
    }

    [Fact]
    public void Create_FromSystemDecimal_IsCanonical()
    {
        Assert.Equal("1", SnowedValue.Create(1.000m).Value);
        Assert.Equal("0", SnowedValue.Create(-0.0m).Value);
        Assert.Equal("-0.5", SnowedValue.Create(-0.50m).Value);
        Assert.Equal("79228162514264337593543950335", SnowedValue.Create(decimal.MaxValue).Value);
    }

    // ── Helpers ───────────────────────────────────────────────────────────

    private static byte[] DecimalBytes(string payload)
    {
        byte[] utf8 = Encoding.UTF8.GetBytes(payload);
        Span<byte> len = stackalloc byte[VarUInt.MaxLength];
        return [0x92, .. len[..VarUInt.Encode((ulong)utf8.Length, len)], .. utf8];
    }

    private static byte[] ObjectWithDecimal(string key, string payload)
    {
        byte[] k = Encoding.UTF8.GetBytes(key);
        return [0x80, (byte)k.Length, .. k, .. DecimalBytes(payload), 0x00];
    }
}
