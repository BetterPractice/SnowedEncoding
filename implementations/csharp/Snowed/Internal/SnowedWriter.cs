using System.Buffers.Binary;
using System.Text;

namespace Snowed.Internal;

/// <summary>
/// Writes a Snowed document to a Stream: an optional Document Header, then one root value, for
/// the chosen encoding target (§7.3, §7.4).
/// </summary>
internal sealed class SnowedWriter
{
    private static readonly UTF8Encoding StrictUtf8 =
        new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);

    private readonly Stream _stream;
    private readonly int _maxDepth;
    private readonly SnowedEncodingTarget _target;
    private readonly bool _writeHeader;
    private int _depth;
    private bool _documentStarted;

    /// <param name="stream">Destination stream.</param>
    /// <param name="maxDepth">
    /// Maximum nesting depth of Arrays and Objects (§7.2). The root container is depth 1;
    /// scalars don't count. Matches <see cref="SnowedReader"/> so the writer never produces
    /// a document the reader rejects.
    /// </param>
    /// <param name="target">The format version to write (§7.4).</param>
    /// <param name="suppressHeader">Omit the Document Header that target 0.4 writes by default (§7.3).</param>
    /// <exception cref="SnowedException"><paramref name="target"/> isn't a supported target.</exception>
    internal SnowedWriter(Stream stream, int maxDepth,
                          SnowedEncodingTarget target = SnowedEncodingTarget.Version0_4,
                          bool suppressHeader = false)
    {
        // The options setter already rejects undefined values; this guards other callers and
        // never falls back to another target (§7.4).
        if (!Enum.IsDefined(target))
            throw new SnowedException($"Unsupported Snowed encoding target {(int)target} (§7.4)");
        _stream = stream;
        _maxDepth = maxDepth;
        _target = target;
        _writeHeader = target == SnowedEncodingTarget.Version0_4 && !suppressHeader;
    }

    internal static SnowedWriter ForOptions(Stream stream, SnowedSerializerOptions options)
        => new(stream, options.MaxDepth, options.EncodingTarget, options.SuppressDocumentHeader);

    // ── Top-level dispatch ────────────────────────────────────────────────

    /// <summary>
    /// Writes one document: the Document Header if the target and options call for one, then
    /// <paramref name="root"/>. A writer writes a single document; each top-level value needs its
    /// own writer, so a header is written exactly once, before the root, and never nested (§7.3).
    /// </summary>
    internal void WriteDocument(SnowedValue root)
    {
        if (_documentStarted)
            throw new InvalidOperationException("A SnowedWriter writes a single document");
        _documentStarted = true;
        if (_writeHeader)
        {
            _stream.WriteByte(TypeBytes.DocumentHeader);
            VarUInt.Write(_stream, TypeBytes.CurrentRevision);
        }
        Write(root);
    }

    internal void Write(SnowedValue value)
    {
        switch (value)
        {
            case SnowedNull:          WriteNull();                          break;
            case SnowedBoolean b:     WriteBoolean(b.Value);                break;
            case SnowedInt64 i:       WriteInt64(i.Value);                  break;
            case SnowedUInt64 u:      WriteUInt64(u.Value);                 break;
            case SnowedFloat64 f:     WriteFloat64(f.Value);                break;
            case SnowedDateTime dt:   WriteDateTime(dt.Value);              break;
            case SnowedBinary bin:    WriteBinary(bin.Value.Span);          break;
            case SnowedString s:      WriteString(s.Value);                 break;
            case SnowedDecimal d:     WriteDecimal(d.Value);                break;
            case SnowedUuid u:        WriteUuid(u);                         break;
            case SnowedArray arr:     WriteArray(arr);                      break;
            case SnowedObject obj:    WriteObject(obj);                     break;
            case SnowedKeyValueArray kva: WriteKeyValueArray(kva);          break;
            default: throw new SnowedException($"Unhandled SnowedValue type: {value.GetType().Name}");
        }
    }

    // ── Scalar writers ────────────────────────────────────────────────────

    internal void WriteNull()             => _stream.WriteByte(0x00);
    internal void WriteBoolean(bool v)    => _stream.WriteByte(v ? (byte)0x03 : (byte)0x02);

    internal void WriteInt64(long v)
    {
        _stream.WriteByte(0x04);
        WriteLE64((ulong)v);
    }

    internal void WriteUInt64(ulong v)
    {
        _stream.WriteByte(0x05);
        WriteLE64(v);
    }

    internal void WriteFloat64(double v)
    {
        _stream.WriteByte(0x08);
        WriteLE64(BitConverter.DoubleToUInt64Bits(v));
    }

    internal void WriteDateTime(DateTimeOffset v)
    {
        double ms = (v.ToUniversalTime() - DateTimeOffset.UnixEpoch).TotalMilliseconds;
        _stream.WriteByte(0x09);
        WriteLE64(BitConverter.DoubleToUInt64Bits(ms));
    }

    internal void WriteBinary(ReadOnlySpan<byte> payload)
    {
        WriteBinaryFamilyHeader(TypeBytes.BinarySubtype, payload.Length);
        _stream.Write(payload);
    }

    internal void WriteString(string v)
    {
        byte[] utf8;
        // Encoding.UTF8 would silently write U+FFFD for a lone surrogate (§5.8: valid UTF-8 only).
        try { utf8 = StrictUtf8.GetBytes(v); }
        catch (EncoderFallbackException ex) { throw new SnowedException("String value is not valid Unicode (unpaired surrogate)", ex); }
        WriteBinaryFamilyHeader(TypeBytes.StringSubtype, utf8.Length);
        _stream.Write(utf8);
    }

    /// <param name="canonical">A canonical decimal string; <see cref="SnowedDecimal"/> only holds those.</param>
    internal void WriteDecimal(string canonical)
    {
        byte[] utf8 = Encoding.UTF8.GetBytes(canonical);
        WriteBinaryFamilyHeader(TypeBytes.DecimalSubtype, utf8.Length);
        _stream.Write(utf8);
    }

    internal void WriteUuid(SnowedUuid u)
    {
        byte[] rfc4122 = u.ToRfc4122Bytes();
        WriteBinaryFamilyHeader(TypeBytes.UuidSubtype, rfc4122.Length);
        _stream.Write(rfc4122);
    }

    internal void WriteArray(SnowedArray arr)
    {
        EnterDepth();
        _stream.WriteByte(0x40);
        foreach (var item in arr.Items)
            Write(item);
        _stream.WriteByte(0xFF);                            // Sentinel
        ExitDepth();
    }

    internal void WriteObject(SnowedObject obj)
    {
        EnterDepth();
        _stream.WriteByte(0x80);
        // SnowedObject stores its keys in NFC and rejects collisions on insert (§6.1).
        var entries = new List<KeyValuePair<string, SnowedValue>>(obj.Pairs);
        // Sort keys for deterministic output
        entries.Sort((a, b) => string.CompareOrdinal(a.Key, b.Key));
        foreach (var kv in entries)
        {
            WriteObjectKey(kv.Key);
            Write(kv.Value);
        }
        _stream.WriteByte(0x00);                            // zero-length key terminator
        ExitDepth();
    }

    /// <summary>
    /// A Key-Value Array (§5.11.1): each pair as an Object with key <c>k</c> then <c>v</c>, in the
    /// order given. Keys are written as ordinary values, so no NFC or key length limit applies.
    /// </summary>
    /// <exception cref="SnowedException">Two pairs have equal keys (by Snowed type and value).</exception>
    internal void WriteKeyValueArray(SnowedKeyValueArray kva)
    {
        EnterDepth();
        var seen = new HashSet<SnowedValue>(SnowedValueEqualityComparer.Instance);
        _stream.WriteByte(0x41);
        foreach (var pair in kva.Pairs)
        {
            if (!seen.Add(pair.Key))
                throw new SnowedException($"Duplicate Key-Value Array key {pair.Key} (§5.11.1)");
            EnterDepth();
            _stream.WriteByte(0x80);
            _stream.WriteByte(0x01);
            _stream.WriteByte((byte)'k');
            Write(pair.Key);
            _stream.WriteByte(0x01);
            _stream.WriteByte((byte)'v');
            Write(pair.Value);
            _stream.WriteByte(0x00);
            ExitDepth();
        }
        _stream.WriteByte(0xFF);                            // Sentinel
        ExitDepth();
    }

    // ── Depth tracking ────────────────────────────────────────────────────

    private void EnterDepth()
    {
        if (++_depth > _maxDepth)
            throw new SnowedException($"Maximum nesting depth {_maxDepth} exceeded");
    }

    private void ExitDepth() => _depth--;

    // ── Helpers ───────────────────────────────────────────────────────────

    /// <param name="key">An object key already in NFC; the byte limits apply to this form (§6.1).</param>
    private void WriteObjectKey(string key)
    {
        byte[] utf8 = Encoding.UTF8.GetBytes(key);
        if (utf8.Length == 0)                               // 0x00 would terminate the object (§6)
            throw new SnowedException("Object key must not be empty");
        if (utf8.Length > 255)
            throw new SnowedException($"Object key '{key}' exceeds 255 UTF-8 bytes ({utf8.Length})");
        _stream.WriteByte((byte)utf8.Length);
        _stream.Write(utf8);
    }

    /// <summary>
    /// The type byte and length of a Binary-family value: 0x90-series with a varuint length for
    /// target 0.4 (§5.7), 0x10-series with a fixed 8-byte little-endian length for 0.3 (§5.7.1).
    /// </summary>
    private void WriteBinaryFamilyHeader(int subtype, int length)
    {
        if (_target == SnowedEncodingTarget.Version0_3)
        {
            _stream.WriteByte((byte)(TypeBytes.FixedBinaryBase + subtype));
            WriteLE64((ulong)length);
        }
        else
        {
            _stream.WriteByte((byte)(TypeBytes.VarBinaryBase + subtype));
            VarUInt.Write(_stream, (ulong)length);
        }
    }

    private void WriteLE64(ulong value)
    {
        Span<byte> buf = stackalloc byte[8];
        BinaryPrimitives.WriteUInt64LittleEndian(buf, value);
        _stream.Write(buf);
    }
}
