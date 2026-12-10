namespace Snowed;

/// <summary>How to handle keys in the encoded document that have no matching property on the target type.</summary>
public enum UnknownFieldHandling
{
    /// <summary>Silently skip unrecognised keys (default).</summary>
    Ignore,
    /// <summary>Throw a <see cref="SnowedException"/> when an unrecognised key is encountered.</summary>
    Error,
}

/// <summary>How to handle duplicate keys within an encoded Object.</summary>
public enum DuplicateKeyHandling
{
    /// <summary>The first occurrence wins; subsequent duplicate keys are ignored (default).</summary>
    FirstWins,
    /// <summary>The last occurrence wins; earlier values are overwritten.</summary>
    LastWins,
    /// <summary>Throw a <see cref="SnowedException"/> when a duplicate key is encountered.</summary>
    Error,
}

/// <summary>
/// The version of the Snowed specification an encoder writes for (§7.4). Decoders read every
/// version regardless of this setting.
/// </summary>
public enum SnowedEncodingTarget
{
    /// <summary>
    /// Format 0.4 (default): Binary, String, Decimal and UUID are written as 0x90–0x93 with a
    /// varuint length, and the document starts with a Document Header (<c>FE 01</c>) unless
    /// <see cref="SnowedSerializerOptions.SuppressDocumentHeader"/> is set.
    /// </summary>
    Version0_4 = 0,

    /// <summary>
    /// Format 0.3, for readers that haven't been upgraded: Binary, String, Decimal and UUID are
    /// written as 0x10–0x13 with a fixed 8-byte little-endian length, and no Document Header is
    /// ever written. Parsers for 0.3 misread 0.4 output (§4.4), so keep this target until every
    /// reader understands 0.4.
    /// </summary>
    Version0_3 = 1,
}

/// <summary>
/// Controls the behaviour of <see cref="SnowedSerializer"/>.
/// </summary>
public sealed class SnowedSerializerOptions
{
    /// <summary>Custom converters consulted before built-in type handling. Evaluated in list order.</summary>
    public IList<SnowedConverter> Converters { get; } = new List<SnowedConverter>();

    /// <summary>
    /// Policy applied to property names when producing object keys.
    /// <c>null</c> means use the property name as-is.
    /// A <see cref="SnowedPropertyNameAttribute"/> on a property always takes precedence.
    /// </summary>
    public SnowedNamingPolicy? PropertyNamingPolicy { get; set; }

    /// <summary>How to handle object keys in encoded data that have no matching target property.</summary>
    public UnknownFieldHandling UnknownFieldHandling { get; set; } = UnknownFieldHandling.Ignore;

    /// <summary>How to handle duplicate object keys encountered during decoding.</summary>
    public DuplicateKeyHandling DuplicateKeyHandling { get; set; } = DuplicateKeyHandling.LastWins;

    /// <summary>
    /// Maximum nesting depth of Arrays and Objects (§7.2) before a <see cref="SnowedException"/>
    /// is thrown, when encoding as well as decoding. The root container is depth 1; scalars don't
    /// count. Because both directions use the same limit, the serializer never writes a document
    /// that it would refuse to read back. Guards against stack overflows from pathologically
    /// nested documents and self-referential object graphs.
    /// </summary>
    public int MaxDepth { get; set; } = 64;

    private SnowedEncodingTarget _encodingTarget = SnowedEncodingTarget.Version0_4;

    /// <summary>
    /// The format version to write (§7.4). Default <see cref="SnowedEncodingTarget.Version0_4"/>.
    /// Affects encoding only: decoding accepts both Binary-family forms and documents with or
    /// without a Document Header.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">The value isn't a defined <see cref="SnowedEncodingTarget"/>.</exception>
    public SnowedEncodingTarget EncodingTarget
    {
        get => _encodingTarget;
        set => _encodingTarget = Enum.IsDefined(value)
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value,
                "Unknown Snowed encoding target; supported targets are Version0_4 and Version0_3 (§7.4)");
    }

    /// <summary>
    /// When <c>true</c>, the encoder omits the Document Header (§7.3) that otherwise starts every
    /// document written for <see cref="SnowedEncodingTarget.Version0_4"/>. Default <c>false</c>.
    /// Has no effect for <see cref="SnowedEncodingTarget.Version0_3"/>, which never writes a header.
    /// </summary>
    public bool SuppressDocumentHeader { get; set; }

    /// <summary>A shared default instance with no customisation.</summary>
    public static SnowedSerializerOptions Default { get; } = new SnowedSerializerOptions();

    /// <summary>Finds the first converter that handles <paramref name="type"/>, or <c>null</c>.</summary>
    internal SnowedConverter? FindConverter(Type type)
    {
        foreach (var c in Converters)
            if (c.CanConvert(type)) return c;
        return null;
    }
}
