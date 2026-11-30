use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use crate::keys::{canonical_decimal, normalize_key, NormalizeError};
use crate::{SnowedValue, DEFAULT_MAX_DEPTH};

/// Errors that can occur while encoding a [`SnowedValue`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// An Object key was empty. Its length byte (0x00) would terminate the
    /// object (§6).
    EmptyKey,
    /// An Object key exceeded 255 UTF-8 bytes after NFC normalization;
    /// holds the normalized key's length.
    KeyTooLong(usize),
    /// Two different keys in one Object are equal after NFC normalization
    /// (§6.1); holds the normalized key.
    KeyCollision(String),
    /// A key isn't pure ASCII and the crate was built without the
    /// `unicode-normalization` feature, so it can't be normalized (§6.1).
    NonAsciiKeyWithoutNormalization,
    /// A Decimal's text is not a finite decimal in plain notation (§5.9),
    /// for example `"NaN"`, `"inf"` or `"1e5"`; holds the text.
    InvalidDecimal(String),
    /// Arrays and Objects were nested more deeply than the maximum depth (§7.2).
    DepthLimitExceeded,
    /// Two pairs in one Key-Value Array have equal keys (§5.11.1): equal by
    /// Snowed type and value, which for Object keys inside a key means equal
    /// after NFC normalization.
    DuplicateMapKey,
}

/// Encodes a [`SnowedValue`] into Snowed binary format.
///
/// Returns the encoded bytes. Object keys are normalized to NFC (§6.1) and
/// written in lexicographic order of the normalized key for deterministic
/// output. Decimal text is validated and written in canonical form (§5.9).
/// Fails if an Object key is empty or longer than 255 UTF-8 bytes after
/// normalization (§6), if two keys collide after normalization, if a Decimal
/// isn't a finite decimal in plain notation, if two pairs of a
/// [`SnowedValue::KeyValueArray`] have equal keys
/// ([`EncodeError::DuplicateMapKey`]; §5.11.1), or with [`EncodeError::DepthLimitExceeded`] if
/// containers are nested deeper than [`DEFAULT_MAX_DEPTH`] (§7.2), so the
/// output is always accepted by [`crate::decode`].
pub fn encode(value: &SnowedValue) -> Result<Vec<u8>, EncodeError> {
    encode_with_max_depth(value, DEFAULT_MAX_DEPTH)
}

/// Like [`encode`], with a caller-chosen maximum nesting depth. The root
/// container counts as depth 1; scalars don't count.
pub fn encode_with_max_depth(value: &SnowedValue, max_depth: usize) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::new();
    append_value(value, &mut out, max_depth)?;
    Ok(out)
}

fn append_le64(v: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Appends `value` to `out`. `remaining` is how many more container levels
/// may be opened; an Array or Object needs at least one.
fn append_value(value: &SnowedValue, out: &mut Vec<u8>, remaining: usize) -> Result<(), EncodeError> {
    match value {
        SnowedValue::Null => {
            out.push(0x00);
        }

        SnowedValue::Bool(false) => {
            out.push(0x02);
        }
        SnowedValue::Bool(true) => {
            out.push(0x03);
        }

        SnowedValue::Int64(i) => {
            out.push(0x04);
            append_le64((*i) as u64, out);
        }

        SnowedValue::UInt64(u) => {
            out.push(0x05);
            append_le64(*u, out);
        }

        SnowedValue::Float64(f) => {
            out.push(0x08);
            append_le64(f.to_bits(), out);
        }

        SnowedValue::DateTime(ms) => {
            out.push(0x09);
            append_le64(ms.to_bits(), out);
        }

        SnowedValue::Binary(bytes) => {
            out.push(0x10);
            append_le64(bytes.len() as u64, out);
            out.extend_from_slice(bytes);
        }

        SnowedValue::String(s) => {
            let utf8 = s.as_bytes();
            out.push(0x11);
            append_le64(utf8.len() as u64, out);
            out.extend_from_slice(utf8);
        }

        SnowedValue::Decimal(s) => {
            let canonical = canonical_decimal(s).ok_or_else(|| EncodeError::InvalidDecimal(s.clone()))?;
            let utf8 = canonical.as_bytes();
            out.push(0x12);
            append_le64(utf8.len() as u64, out);
            out.extend_from_slice(utf8);
        }

        SnowedValue::Uuid(bytes) => {
            out.push(0x13);
            append_le64(16, out);
            out.extend_from_slice(bytes);
        }

        SnowedValue::Array(elements) => {
            let remaining = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
            out.push(0x40);
            for elem in elements {
                append_value(elem, out, remaining)?;
            }
            out.push(0xFF);
        }

        SnowedValue::KeyValueArray(pairs) => {
            let remaining = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
            out.push(0x41);
            // The encoding is canonical (Object keys normalized and sorted,
            // Decimals canonical), so equal keys (§5.11.1) encode to equal
            // bytes.
            let mut seen: BTreeSet<Vec<u8>> = BTreeSet::new();
            for (key, val) in pairs {
                // Each pair is an Object, one level below the Key-Value Array (§7.2).
                let inner = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
                out.extend_from_slice(&[0x80, 0x01, b'k']);
                let start = out.len();
                append_value(key, out, inner)?;
                if !seen.insert(out[start..].to_vec()) {
                    return Err(EncodeError::DuplicateMapKey);
                }
                out.extend_from_slice(&[0x01, b'v']);
                append_value(val, out, inner)?;
                out.push(0x00);
            }
            out.push(0xFF);
        }

        SnowedValue::Object(map) => {
            let remaining = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
            out.push(0x80);
            // Fast path: when every key is already NFC (always true for
            // ASCII keys), the keys are distinct as written and BTreeMap
            // iteration gives sorted, deterministic output.
            let mut any_changed = false;
            for key in map.keys() {
                if normalize_key(key).map_err(EncodeError::from)?.is_some() {
                    any_changed = true;
                    break;
                }
            }
            if !any_changed {
                for (key, val) in map {
                    append_key(key, out)?;
                    append_value(val, out, remaining)?;
                }
            } else {
                // Re-key by the normalized form, failing on collisions (§6.1).
                let mut normalized: BTreeMap<String, &SnowedValue> = BTreeMap::new();
                for (key, val) in map {
                    let nfc = normalize_key(key)
                        .map_err(EncodeError::from)?
                        .unwrap_or_else(|| key.clone());
                    if normalized.contains_key(&nfc) {
                        return Err(EncodeError::KeyCollision(nfc));
                    }
                    normalized.insert(nfc, val);
                }
                for (key, val) in normalized {
                    append_key(&key, out)?;
                    append_value(val, out, remaining)?;
                }
            }
            out.push(0x00); // zero-length key terminates object
        }
    }
    Ok(())
}

/// Writes an already-normalized key with its length byte.
fn append_key(key: &str, out: &mut Vec<u8>) -> Result<(), EncodeError> {
    let key_bytes = key.as_bytes();
    // Keys are 1–255 UTF-8 bytes (§6); 0x00 would end the object.
    let len = match key_bytes.len() {
        0 => return Err(EncodeError::EmptyKey),
        n @ 1..=255 => n as u8,
        n => return Err(EncodeError::KeyTooLong(n)),
    };
    out.push(len);
    out.extend_from_slice(key_bytes);
    Ok(())
}

impl From<NormalizeError> for EncodeError {
    fn from(e: NormalizeError) -> Self {
        match e {
            NormalizeError::NonAsciiWithoutNormalization => EncodeError::NonAsciiKeyWithoutNormalization,
        }
    }
}

/// The canonical encoding of a map key, used to compare keys by Snowed type
/// and value (§5.11.1). No depth limit: the key was already depth-checked
/// as part of the value it came from.
pub(crate) fn canonical_key(value: &SnowedValue) -> Result<Vec<u8>, EncodeError> {
    encode_with_max_depth(value, usize::MAX)
}
