use alloc::vec::Vec;

use crate::{SnowedValue, DEFAULT_MAX_DEPTH};

/// Errors that can occur while encoding a [`SnowedValue`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// An Object key was empty. Its length byte (0x00) would terminate the
    /// object (§6).
    EmptyKey,
    /// An Object key exceeded 255 UTF-8 bytes; holds the key's length.
    KeyTooLong(usize),
    /// Arrays and Objects were nested more deeply than the maximum depth (§7.2).
    DepthLimitExceeded,
}

/// Encodes a [`SnowedValue`] into Snowed binary format.
///
/// Returns the encoded bytes. Object keys are written in lexicographic order
/// for deterministic output. Fails if an Object key is empty or longer than
/// 255 UTF-8 bytes (§6), or with [`EncodeError::DepthLimitExceeded`] if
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
            let utf8 = s.as_bytes();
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

        SnowedValue::Object(map) => {
            let remaining = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
            out.push(0x80);
            // BTreeMap iterates in key-sorted order, giving deterministic output.
            for (key, val) in map {
                let key_bytes = key.as_bytes();
                // Keys are 1–255 UTF-8 bytes (§6); 0x00 would end the object.
                let len = match key_bytes.len() {
                    0 => return Err(EncodeError::EmptyKey),
                    n @ 1..=255 => n as u8,
                    n => return Err(EncodeError::KeyTooLong(n)),
                };
                out.push(len);
                out.extend_from_slice(key_bytes);
                append_value(val, out, remaining)?;
            }
            out.push(0x00); // zero-length key terminates object
        }
    }
    Ok(())
}
