using System.Text;

namespace Snowed.Internal;

/// <summary>NFC normalization of object keys (spec §6.1).</summary>
internal static class KeyNormalization
{
    /// <summary>
    /// The NFC form of <paramref name="key"/>. Pure-ASCII keys, the common case, are already in
    /// NFC and are returned as-is without calling the normalizer.
    /// </summary>
    /// <exception cref="SnowedException">The key is not valid UTF-16 (for example, a lone surrogate).</exception>
    internal static string Normalize(string key)
    {
        foreach (char c in key)
        {
            if (c >= 0x80) return NormalizeNonAscii(key);
        }
        return key;
    }

    private static string NormalizeNonAscii(string key)
    {
        try { return key.Normalize(NormalizationForm.FormC); }
        catch (ArgumentException ex) { throw new SnowedException("Object key is not valid Unicode", ex); }
    }

    internal static SnowedException Collision(string first, string second, string nfc)
        => new($"Object keys '{Escape(first)}' and '{Escape(second)}' are both '{nfc}' after NFC normalization (§6.1)");

    // Shows the code points, since the two colliding keys usually render identically.
    private static string Escape(string s)
    {
        var sb = new StringBuilder();
        foreach (char c in s)
        {
            if (c < 0x80) sb.Append(c);
            else sb.Append($"\\u{(int)c:X4}");
        }
        return sb.ToString();
    }
}
