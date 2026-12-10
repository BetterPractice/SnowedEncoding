use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};

use crate::keys::{normalize_key, NormalizeError};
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
    /// A reserved type byte (0x90–0xFE) appeared where a value was expected.
    /// Reserved bytes belong to no base type and are never rounded down
    /// (§4.5); holds the byte. (In key-length position they are ordinary
    /// key lengths.)
    ReservedType(u8),
    /// A value's length field doesn't fit in `usize` on this target.
    LengthOverflow,
    /// A Binary-family length `varuint` was not in its shortest form: a
    /// multi-byte encoding ending in 0x00, such as `85 00` for 5 (§3.3).
    NonMinimalVarUint,
    /// A Binary-family length `varuint` was longer than 10 bytes, or its
    /// 10th byte was above 0x01, so it exceeds 2⁶⁴ − 1 (§3.3).
    VarUintOverflow,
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
    let mut reader = Reader::new(input, max_depth);
    let value = reader.read_value()?;
    if reader.remaining() > 0 {
        return Err(DecodeError::TrailingBytes);
    }
    Ok(value)
}

// ────────────────────────────────────────────────────────────────────────────

/// Returns true if `b` is a reserved type byte (0x90–0xFE, §4.5): one that
/// belongs to no base type, so a decoder fails rather than rounding it down.
/// Only meaningful in value-type position; in key-length position these
/// bytes are ordinary lengths (144–254).
pub(crate) const fn is_reserved_type(b: u8) -> bool {
    matches!(b, 0x90..=0xFE)
}

/// Returns true if `b` is in the Object base type's range (0x80–0x8F, §4.3).
pub(crate) const fn is_object_type(b: u8) -> bool {
    matches!(b, 0x80..=0x8F)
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

    /// Reads a Binary-family length (`varuint`, §3.3).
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

    // ── Length-prefixed payload (Binary family) ──────────────────────────────

    fn read_length_prefixed(&mut self) -> Result<&'a [u8], DecodeError> {
        let len = self.read_varuint()?;
        let count = usize::try_from(len).map_err(|_| DecodeError::LengthOverflow)?;
        self.read_bytes(count)
    }

    // ── Core value reader ────────────────────────────────────────────────────

    fn read_value(&mut self) -> Result<SnowedValue, DecodeError> {
        let type_byte = self.read_byte()?;
        self.read_value_with_type(type_byte)
    }

    fn read_value_with_type(&mut self, type_byte: u8) -> Result<SnowedValue, DecodeError> {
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

            // ── Binary family (0x10–0x3F) ────────────────────────────────────
            0x10 => {
                let bytes = self.read_length_prefixed()?;
                Ok(SnowedValue::Binary(bytes.to_vec()))
            }
            0x11 => {
                let bytes = self.read_length_prefixed()?;
                let s = core::str::from_utf8(bytes).map_err(|_| DecodeError::InvalidUtf8)?;
                Ok(SnowedValue::String(s.to_string()))
            }
            0x12 => {
                let bytes = self.read_length_prefixed()?;
                let s = core::str::from_utf8(bytes)
                    .ok()
                    .filter(|s| is_plain_decimal(s))
                    .ok_or(DecodeError::InvalidDecimalString)?;
                Ok(SnowedValue::Decimal(s.to_string()))
            }
            0x13 => {
                let len = self.read_varuint()?;
                if len != 16 {
                    return Err(DecodeError::InvalidUuidLength(len));
                }
                let bytes = self.read_bytes(16)?;
                let arr: [u8; 16] = bytes.try_into().map_err(|_| DecodeError::UnexpectedEof)?;
                Ok(SnowedValue::Uuid(arr))
            }
            0x14..=0x3F => {
                // Unknown Binary subtype → decode as Binary (base type round-down, §4.4)
                let bytes = self.read_length_prefixed()?;
                Ok(SnowedValue::Binary(bytes.to_vec()))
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

            // ── Reserved (0x90–0xFE): no base type, never rounded down (§4.5) ─
            0x90..=0xFE => Err(DecodeError::ReservedType(type_byte)),

            // ── Sentinel (0xFF) ──────────────────────────────────────────────
            0xFF => Err(DecodeError::UnexpectedSentinel),
        }
    }

    /// Reads one Key-Value Array pair Object (§5.11.1), whose type byte
    /// `type_byte` was already read: exactly the keys `k` and `v`, in
    /// either order. The pair counts as a nesting level (§7.2).
    fn read_pair(&mut self, type_byte: u8) -> Result<(SnowedValue, SnowedValue), DecodeError> {
        if is_reserved_type(type_byte) {
            return Err(DecodeError::ReservedType(type_byte));
        }
        if !is_object_type(type_byte) {
            return Err(DecodeError::InvalidKeyValuePair);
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
