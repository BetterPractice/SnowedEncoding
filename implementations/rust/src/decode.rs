use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};

use crate::keys::{normalize_key, NormalizeError};
use crate::types::{layout, Layout, DECIMAL, HEADER, SENTINEL, STRING, UUID};
use crate::varuint::{self, VarUintError};
use crate::SnowedValue;

/// Errors that can occur while decoding Snowed binary data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Input ended before a complete value could be read.
    UnexpectedEof,
    /// A String or Object key contained invalid UTF-8.
    InvalidUtf8,
    /// A Decimal value's payload was not a decimal number in plain notation
    /// (optional `-`, digits, optionally `.` and digits; §5.9).
    InvalidDecimalString,
    /// A UUID value's length field was not exactly 16.
    InvalidUuidLength(u64),
    /// A Sentinel byte (0xFF) appeared where a value was expected.
    UnexpectedSentinel,
    /// A value's length field doesn't fit in `usize` on this target.
    LengthOverflow,
    /// A `varuint` (a 0x90–0xAF Binary-family length, or a Document Header
    /// revision) was not in its shortest form: a multi-byte encoding ending
    /// in 0x00, such as `85 00` for 5 (§3.3).
    NonMinimalVarUint,
    /// A `varuint` (a 0x90–0xAF Binary-family length, or a Document Header
    /// revision) was longer than 10 bytes, or its 10th byte was above 0x01,
    /// so it exceeds 2⁶⁴ − 1 (§3.3).
    VarUintOverflow,
    /// A reserved type byte (0xB0–0xDF, 0xF0–0xFD) or a Vector element type
    /// (0xE0–0xEF) appeared where a value was expected (§4.5). Unlike an
    /// unknown subtype, these never round down; holds the byte.
    ReservedType(u8),
    /// A Document Header (0xFE) appeared anywhere other than before the root
    /// value: nested, or straight after the root's header (§7.3).
    UnexpectedHeader,
    /// Trailing bytes remain after the root value was fully read.
    TrailingBytes,
    /// Arrays and Objects were nested more deeply than the maximum depth (§7.2).
    DepthLimitExceeded,
    /// Two keys in one Object have different bytes but are equal after NFC
    /// normalization (§6.1); holds the normalized key.
    KeyCollision(String),
    /// A key isn't pure ASCII and the crate was built without the
    /// `unicode-normalization` feature, so it can't be normalized (§6.1).
    NonAsciiKeyWithoutNormalization,
    /// An Object key is longer than 255 UTF-8 bytes after NFC normalization,
    /// so it couldn't be encoded again (§6.1); holds the normalized length.
    KeyTooLong(usize),
    /// A Key-Value Array element isn't a pair Object with exactly the keys
    /// `k` and `v` (§5.11.1).
    InvalidKeyValuePair,
    /// Two pairs in one Key-Value Array have equal keys, by Snowed type and
    /// value (§5.11.1).
    DuplicateMapKey,
}

impl From<VarUintError> for DecodeError {
    fn from(e: VarUintError) -> Self {
        match e {
            VarUintError::Truncated => DecodeError::UnexpectedEof,
            VarUintError::NonMinimal => DecodeError::NonMinimalVarUint,
            VarUintError::Overflow => DecodeError::VarUintOverflow,
        }
    }
}

impl From<NormalizeError> for DecodeError {
    fn from(e: NormalizeError) -> Self {
        match e {
            NormalizeError::NonAsciiWithoutNormalization => DecodeError::NonAsciiKeyWithoutNormalization,
        }
    }
}

/// The default maximum nesting depth of Arrays and Objects (§7.2). The root
/// container counts as depth 1; scalars don't count.
pub const DEFAULT_MAX_DEPTH: usize = 64;

/// Decodes a single Snowed value from `input`.
///
/// The value may be preceded by a Document Header (§7.3), whatever revision
/// it names; use [`decode_document`] to learn the revision. Binary, String,
/// Decimal and UUID are read in either form, fixed-length (0x10–0x13) or
/// `varuint` (0x90–0x93), in any mix (§5.7.1). Reserved and Vector element
/// type bytes are rejected with [`DecodeError::ReservedType`], and a header
/// anywhere but before the root with [`DecodeError::UnexpectedHeader`].
///
/// Returns the decoded [`SnowedValue`]. Object keys are normalized to NFC
/// (§6.1); two keys whose bytes differ but which are equal after
/// normalization are rejected with [`DecodeError::KeyCollision`], while
/// byte-identical duplicate keys keep the last value. A key longer than 255
/// bytes after normalization is rejected with [`DecodeError::KeyTooLong`].
/// Trailing bytes after the root value
/// are rejected with [`DecodeError::TrailingBytes`]. A Key-Value Array
/// (0x41) whose elements aren't `k`/`v` pair Objects is rejected with
/// [`DecodeError::InvalidKeyValuePair`], and one with two equal keys with
/// [`DecodeError::DuplicateMapKey`] (§5.11.1). Containers nested deeper
/// than [`DEFAULT_MAX_DEPTH`] are rejected with
/// [`DecodeError::DepthLimitExceeded`].
pub fn decode(input: &[u8]) -> Result<SnowedValue, DecodeError> {
    decode_with_max_depth(input, DEFAULT_MAX_DEPTH)
}

/// Like [`decode`], with a caller-chosen maximum nesting depth.
pub fn decode_with_max_depth(input: &[u8], max_depth: usize) -> Result<SnowedValue, DecodeError> {
    decode_document(input, max_depth).map(|doc| doc.value)
}

/// A decoded root value, with the revision named by the Document Header
/// before it (§7.3).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Document {
    /// The header's revision, or `None` when the value had no header (as in
    /// anything written by 0.3 or with the header suppressed). Any revision
    /// is accepted, including 0 and ones newer than this crate knows; it
    /// never changes how the value is parsed.
    pub revision: Option<u64>,
    /// The root value.
    pub value: SnowedValue,
}

/// Like [`decode_with_max_depth`], also returning the Document Header's
/// revision, if there was a header.
///
/// ```
/// use snowed::{decode_document, DEFAULT_MAX_DEPTH, SnowedValue};
///
/// let doc = decode_document(&[0xFE, 0x01, 0x00], DEFAULT_MAX_DEPTH).unwrap();
/// assert_eq!((doc.revision, doc.value), (Some(1), SnowedValue::Null));
///
/// let doc = decode_document(&[0x00], DEFAULT_MAX_DEPTH).unwrap();
/// assert_eq!(doc.revision, None);
/// ```
pub fn decode_document(input: &[u8], max_depth: usize) -> Result<Document, DecodeError> {
    let (doc, used) = decode_prefix(input, max_depth)?;
    if used < input.len() {
        return Err(DecodeError::TrailingBytes);
    }
    Ok(doc)
}

/// Decodes one root value, with its optional Document Header, from the
/// start of `input`, and returns it with the number of bytes it took.
/// Nothing after the root value is read, so a buffer holding several
/// values, each with or without its own header (§7.1), can be read by
/// calling this again on the rest.
///
/// ```
/// use snowed::{decode_prefix, encode, DEFAULT_MAX_DEPTH, SnowedValue};
///
/// let mut stream = encode(&SnowedValue::Int64(1)).unwrap();
/// stream.extend(encode(&SnowedValue::Bool(true)).unwrap());
///
/// let mut rest = &stream[..];
/// let mut values = Vec::new();
/// while !rest.is_empty() {
///     let (doc, used) = decode_prefix(rest, DEFAULT_MAX_DEPTH).unwrap();
///     values.push(doc.value);
///     rest = &rest[used..];
/// }
/// assert_eq!(values, [SnowedValue::Int64(1), SnowedValue::Bool(true)]);
/// ```
pub fn decode_prefix(input: &[u8], max_depth: usize) -> Result<(Document, usize), DecodeError> {
    let mut reader = Reader::new(input, max_depth);
    let mut type_byte = reader.read_byte()?;
    let mut revision = None;
    if type_byte == HEADER {
        revision = Some(reader.read_varuint()?);
        // A header must be followed by a root value: at the end of the
        // input this is UnexpectedEof, and a second header is rejected by
        // `read_value_with_type`.
        type_byte = reader.read_byte()?;
    }
    let value = reader.read_value_with_type(type_byte)?;
    Ok((Document { revision, value }, reader.pos))
}

// ────────────────────────────────────────────────────────────────────────────

/// Returns true if `s` is a decimal in plain notation (§5.9): an optional
/// `-`, one or more ASCII digits, and optionally `.` followed by one or more
/// ASCII digits.
pub(crate) fn is_plain_decimal(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match s.split_once('.') {
        Some((int, frac)) => (int, Some(frac)),
        None => (s, None),
    };
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    digits(int) && frac.is_none_or(digits)
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    depth: usize,
    max_depth: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], max_depth: usize) -> Self {
        Self { data, pos: 0, depth: 0, max_depth }
    }

    fn enter(&mut self) -> Result<(), DecodeError> {
        if self.depth >= self.max_depth {
            return Err(DecodeError::DepthLimitExceeded);
        }
        self.depth += 1;
        Ok(())
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_byte(&mut self) -> Result<u8, DecodeError> {
        if self.pos >= self.data.len() {
            return Err(DecodeError::UnexpectedEof);
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn read_le64(&mut self) -> Result<u64, DecodeError> {
        if self.remaining() < 8 {
            return Err(DecodeError::UnexpectedEof);
        }
        let bytes: [u8; 8] = self.data[self.pos..self.pos + 8]
            .try_into()
            .map_err(|_| DecodeError::UnexpectedEof)?;
        self.pos += 8;
        Ok(u64::from_le_bytes(bytes))
    }

    /// Reads a minimal `varuint` (§3.3).
    fn read_varuint(&mut self) -> Result<u64, DecodeError> {
        let (value, used) = varuint::read(&self.data[self.pos.min(self.data.len())..])?;
        self.pos += used;
        Ok(value)
    }

    fn read_bytes(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        if count > self.remaining() {
            return Err(DecodeError::UnexpectedEof);
        }
        let slice = &self.data[self.pos..self.pos + count];
        self.pos += count;
        Ok(slice)
    }

    // ── Binary family, either form ───────────────────────────────────────────

    /// Reads a Binary-family length: a minimal `varuint` (0x90–0xAF) or 8
    /// bytes little-endian (0x10–0x3F, §5.7.1).
    fn read_length(&mut self, varuint: bool) -> Result<u64, DecodeError> {
        if varuint {
            self.read_varuint()
        } else {
            self.read_le64()
        }
    }

    /// Reads a Binary-family value of either form. `subtype` is the
    /// fixed-length type byte; both forms decode identically.
    fn read_binary(&mut self, subtype: u8, varuint: bool) -> Result<SnowedValue, DecodeError> {
        let len = self.read_length(varuint)?;
        if subtype == UUID {
            if len != 16 {
                return Err(DecodeError::InvalidUuidLength(len));
            }
            let bytes = self.read_bytes(16)?;
            let arr: [u8; 16] = bytes.try_into().map_err(|_| DecodeError::UnexpectedEof)?;
            return Ok(SnowedValue::Uuid(arr));
        }
        let count = usize::try_from(len).map_err(|_| DecodeError::LengthOverflow)?;
        let bytes = self.read_bytes(count)?;
        match subtype {
            STRING => {
                let s = core::str::from_utf8(bytes).map_err(|_| DecodeError::InvalidUtf8)?;
                Ok(SnowedValue::String(s.to_string()))
            }
            DECIMAL => {
                let s = core::str::from_utf8(bytes)
                    .ok()
                    .filter(|s| is_plain_decimal(s))
                    .ok_or(DecodeError::InvalidDecimalString)?;
                Ok(SnowedValue::Decimal(s.to_string()))
            }
            // 0x10 Binary, and unknown subtypes rounded down to it (§4.4),
            // including Vector (0x94), which isn't implemented yet.
            _ => Ok(SnowedValue::Binary(bytes.to_vec())),
        }
    }

    // ── Core value reader ────────────────────────────────────────────────────

    /// Reads a value whose type byte `type_byte` was already read, where a
    /// value (not a header) is expected.
    fn read_value_with_type(&mut self, type_byte: u8) -> Result<SnowedValue, DecodeError> {
        match layout(type_byte) {
            Layout::Binary { subtype, varuint } => return self.read_binary(subtype, varuint),
            Layout::Reserved => return Err(DecodeError::ReservedType(type_byte)),
            Layout::Header => return Err(DecodeError::UnexpectedHeader),
            _ => {}
        }
        match type_byte {
            // ── Null family (0x00–0x03) ──────────────────────────────────────
            0x00 | 0x01 => Ok(SnowedValue::Null),
            0x02 => Ok(SnowedValue::Bool(false)),
            0x03 => Ok(SnowedValue::Bool(true)),

            // ── Int family (0x04–0x07) ───────────────────────────────────────
            0x04 => {
                let bits = self.read_le64()?;
                Ok(SnowedValue::Int64(bits as i64))
            }
            0x05 => {
                let v = self.read_le64()?;
                Ok(SnowedValue::UInt64(v))
            }
            0x06 | 0x07 => {
                // Unknown Int subtype → decode as Int64 (base type round-down, §4.4)
                let bits = self.read_le64()?;
                Ok(SnowedValue::Int64(bits as i64))
            }

            // ── Float family (0x08–0x0F) ─────────────────────────────────────
            0x08 => {
                let bits = self.read_le64()?;
                Ok(SnowedValue::Float64(f64::from_bits(bits)))
            }
            0x09 => {
                let bits = self.read_le64()?;
                Ok(SnowedValue::DateTime(f64::from_bits(bits)))
            }
            0x0A..=0x0F => {
                // Unknown Float subtype → decode as Float64 (base type round-down, §4.4)
                let bits = self.read_le64()?;
                Ok(SnowedValue::Float64(f64::from_bits(bits)))
            }

            // ── Key-Value Array (0x41) ───────────────────────────────────────
            0x41 => {
                self.enter()?;
                let mut pairs = Vec::new();
                // Canonical encodings of the keys so far (§5.11.1).
                let mut seen: BTreeSet<Vec<u8>> = BTreeSet::new();
                loop {
                    let next = self.read_byte()?;
                    if next == 0xFF {
                        break;
                    }
                    let (key, value) = self.read_pair(next)?;
                    let canonical = crate::encode::canonical_key(&key).map_err(|_| DecodeError::DuplicateMapKey)?;
                    if !seen.insert(canonical) {
                        return Err(DecodeError::DuplicateMapKey);
                    }
                    pairs.push((key, value));
                }
                self.depth -= 1;
                Ok(SnowedValue::KeyValueArray(pairs))
            }

            // ── Array family (0x40–0x7F) ─────────────────────────────────────
            0x40 | 0x42..=0x7F => {
                self.enter()?;
                let mut elements = Vec::new();
                loop {
                    let next = self.read_byte()?;
                    if next == 0xFF {
                        break;
                    }
                    elements.push(self.read_value_with_type(next)?);
                }
                self.depth -= 1;
                Ok(SnowedValue::Array(elements))
            }

            // ── Object family (0x80–0x8F) ────────────────────────────────────
            0x80..=0x8F => {
                self.enter()?;
                let mut map: BTreeMap<String, SnowedValue> = BTreeMap::new();
                // Raw bytes of the keys that normalization changed, by
                // normalized key; any other key's raw bytes are its
                // normalized bytes. Stays empty (no allocation) unless a key
                // isn't in NFC.
                let mut raw_of_changed: BTreeMap<String, &'a [u8]> = BTreeMap::new();
                loop {
                    let key_len = self.read_byte()?;
                    if key_len == 0x00 {
                        break; // zero-length key terminates (§5.12)
                    }
                    let key_bytes = self.read_bytes(key_len as usize)?;
                    let raw = core::str::from_utf8(key_bytes).map_err(|_| DecodeError::InvalidUtf8)?;
                    let normalized = normalize_key(raw)?;
                    let changed = normalized.is_some();
                    let key = normalized.unwrap_or_else(|| raw.to_string());
                    if key.len() > 255 {
                        return Err(DecodeError::KeyTooLong(key.len()));
                    }
                    if map.contains_key(&key) {
                        let previous_raw = raw_of_changed.get(&key).copied().unwrap_or(key.as_bytes());
                        if previous_raw != key_bytes {
                            return Err(DecodeError::KeyCollision(key));
                        }
                    }
                    if changed {
                        raw_of_changed.insert(key.clone(), key_bytes);
                    }
                    let value_type = self.read_byte()?;
                    if value_type == 0xFF {
                        break; // Sentinel in value position terminates (§5.12)
                    }
                    let value = self.read_value_with_type(value_type)?;
                    map.insert(key, value);
                }
                self.depth -= 1;
                Ok(SnowedValue::Object(map))
            }

            // ── Sentinel (0xFF) ──────────────────────────────────────────────
            SENTINEL => Err(DecodeError::UnexpectedSentinel),

            // The Binary families, reserved bytes and the header were
            // handled above.
            _ => unreachable!("type byte 0x{:02X} classified above", type_byte),
        }
    }

    /// Reads one Key-Value Array pair Object (§5.11.1), whose type byte
    /// `type_byte` was already read: exactly the keys `k` and `v`, in
    /// either order. The pair counts as a nesting level (§7.2).
    fn read_pair(&mut self, type_byte: u8) -> Result<(SnowedValue, SnowedValue), DecodeError> {
        match layout(type_byte) {
            Layout::Object => {}
            Layout::Reserved => return Err(DecodeError::ReservedType(type_byte)),
            Layout::Header => return Err(DecodeError::UnexpectedHeader),
            _ => return Err(DecodeError::InvalidKeyValuePair),
        }
        self.enter()?;
        let mut key = None;
        let mut value = None;
        loop {
            let key_len = self.read_byte()?;
            if key_len == 0x00 {
                break;
            }
            let name = self.read_bytes(key_len as usize)?;
            let slot = match name {
                b"k" => &mut key,
                b"v" => &mut value,
                _ => return Err(DecodeError::InvalidKeyValuePair),
            };
            if slot.is_some() {
                return Err(DecodeError::InvalidKeyValuePair);
            }
            let value_type = self.read_byte()?;
            if value_type == 0xFF {
                break; // Sentinel in value position ends the pair; this entry has no value
            }
            *slot = Some(self.read_value_with_type(value_type)?);
        }
        self.depth -= 1;
        match (key, value) {
            (Some(k), Some(v)) => Ok((k, v)),
            _ => Err(DecodeError::InvalidKeyValuePair),
        }
    }
}
