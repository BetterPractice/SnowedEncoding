using System.Buffers.Binary;
using System.Text;

namespace Snowed.Internal;

/// <summary>Writes Snowed values to a Stream.</summary>
internal sealed class SnowedWriter
{
    private static readonly UTF8Encoding StrictUtf8 =
        new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);

    private readonly Stream _stream;
    private readonly int _maxDepth;
    private int _depth;

    /// <param name="stream">Destination stream.</param>
    /// <param name="maxDepth">
    /// Maximum nesting depth of Arrays and Objects (§7.2). The root container is depth 1;
    /// scalars don't count. Matches <see cref="SnowedReader"/> so the writer never produces
    /// a document the reader rejects.
    /// </param>
    internal SnowedWriter(Stream stream, int maxDepth) { _stream = stream; _maxDepth = maxDepth; }

    // ── Top-level dispatch ────────────────────────────────────────────────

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
        _stream.WriteByte(0x10);
        VarUInt.Write(_stream, (ulong)payload.Length);
        _stream.Write(payload);
    }

    internal void WriteString(string v)
    {
        byte[] utf8;
        // Encoding.UTF8 would silently write U+FFFD for a lone surrogate (§5.8: valid UTF-8 only).
        try { utf8 = StrictUtf8.GetBytes(v); }
        catch (EncoderFallbackException ex) { throw new SnowedException("String value is not valid Unicode (unpaired surrogate)", ex); }
        _stream.WriteByte(0x11);
        VarUInt.Write(_stream, (ulong)utf8.Length);
        _stream.Write(utf8);
    }

    /// <param name="canonical">A canonical decimal string; <see cref="SnowedDecimal"/> only holds those.</param>
    internal void WriteDecimal(string canonical)
    {
        byte[] utf8 = Encoding.UTF8.GetBytes(canonical);
        _stream.WriteByte(0x12);
        VarUInt.Write(_stream, (ulong)utf8.Length);
        _stream.Write(utf8);
    }

    internal void WriteUuid(SnowedUuid u)
    {
        byte[] rfc4122 = u.ToRfc4122Bytes();
        _stream.WriteByte(0x13);
        VarUInt.Write(_stream, 16);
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

    private void WriteLE64(ulong value)
    {
        Span<byte> buf = stackalloc byte[8];
        BinaryPrimitives.WriteUInt64LittleEndian(buf, value);
        _stream.Write(buf);
    }
}
