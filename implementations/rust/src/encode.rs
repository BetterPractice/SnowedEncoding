use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};
use core::fmt;
use core::str::FromStr;

use crate::keys::{canonical_decimal, normalize_key, NormalizeError};
use crate::types::{self, BINARY, DECIMAL, HEADER, STRING, UUID};
use crate::varuint;
use crate::{SnowedValue, DEFAULT_MAX_DEPTH};

/// The version of the specification an encoder writes for (§7.4).
///
/// Decoders read every target's output; the target only decides what is
/// written:
///
/// | Target | Binary, String, Decimal, UUID | Document Header |
/// |---|---|---|
/// | [`V0_4`](Self::V0_4) (default) | 0x90–0x93, `varuint` length | `FE 01`, unless suppressed |
/// | [`V0_3`](Self::V0_3) | 0x10–0x13, 8-byte LE length | never |
///
/// Every other type is written identically. Parse one from its version
/// string with [`str::parse`]: `"0.4"` and `"0.3"` are accepted, and any
/// other string is a [`ParseEncodingTargetError`], never a fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EncodingTarget {
    /// Spec 0.4: the `varuint` Binary family and a Document Header.
    #[default]
    V0_4,
    /// Spec 0.3, for parsers that don't know 0.4 yet: the fixed-length
    /// Binary family (§5.7.1) and no Document Header.
    V0_3,
}

impl EncodingTarget {
    /// The version string: `"0.4"` or `"0.3"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            EncodingTarget::V0_4 => "0.4",
            EncodingTarget::V0_3 => "0.3",
        }
    }

    /// The Document Header revision this target writes (§7.3), or `None`
    /// for a target that never writes a header.
    pub const fn revision(self) -> Option<u64> {
        match self {
            EncodingTarget::V0_4 => Some(types::REVISION_0_4),
            EncodingTarget::V0_3 => None,
        }
    }

    /// The type byte of a Binary-family value. `subtype` is the fixed-length
    /// type byte (0x10–0x13).
    pub(crate) const fn binary_type(self, subtype: u8) -> u8 {
        match self {
            EncodingTarget::V0_4 => subtype + 0x80,
            EncodingTarget::V0_3 => subtype,
        }
    }

    /// Appends a Binary-family value: type byte, length in this target's
    /// form, then the payload.
    pub(crate) fn write_binary(self, subtype: u8, payload: &[u8], out: &mut Vec<u8>) {
        out.push(self.binary_type(subtype));
        match self {
            EncodingTarget::V0_4 => varuint::write(payload.len() as u64, out),
            EncodingTarget::V0_3 => out.extend_from_slice(&(payload.len() as u64).to_le_bytes()),
        }
        out.extend_from_slice(payload);
    }
}

impl fmt::Display for EncodingTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that names no supported [`EncodingTarget`]; holds the string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseEncodingTargetError(pub String);

impl fmt::Display for ParseEncodingTargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported Snowed encoding target {:?} (expected \"0.4\" or \"0.3\")", self.0)
    }
}

impl core::error::Error for ParseEncodingTargetError {}

impl FromStr for EncodingTarget {
    type Err = ParseEncodingTargetError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "0.4" => Ok(EncodingTarget::V0_4),
            "0.3" => Ok(EncodingTarget::V0_3),
            _ => Err(ParseEncodingTargetError(String::from(s))),
        }
    }
}

/// Encoder settings, shared by [`encode_with_options`] and, with the `serde`
/// feature, `snowed::serde::Serializer::with_options`.
///
/// The default writes for target 0.4 with a Document Header (`FE 01`) and a
/// maximum nesting depth of [`DEFAULT_MAX_DEPTH`]:
///
/// ```
/// use snowed::{encode, encode_with_options, EncodeOptions, EncodingTarget, SnowedValue};
///
/// let v = SnowedValue::String("hi".into());
/// assert_eq!(encode(&v).unwrap(), [0xFE, 0x01, 0x91, 0x02, b'h', b'i']);
///
/// // No header.
/// let bare = EncodeOptions::new().write_header(false);
/// assert_eq!(encode_with_options(&v, &bare).unwrap(), [0x91, 0x02, b'h', b'i']);
///
/// // For 0.3 parsers: fixed 8-byte lengths and never a header.
/// let legacy = EncodeOptions::new().target("0.3".parse().unwrap());
/// assert_eq!(legacy.target, EncodingTarget::V0_3);
/// assert_eq!(
///     encode_with_options(&v, &legacy).unwrap(),
///     [0x11, 0x02, 0, 0, 0, 0, 0, 0, 0, b'h', b'i'],
/// );
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EncodeOptions {
    /// The spec version to write for (§7.4). Default [`EncodingTarget::V0_4`].
    pub target: EncodingTarget,
    /// Whether to write a Document Header before each root value (§7.3).
    /// Default `true`. Only target 0.4 has a header, so this has no effect
    /// for [`EncodingTarget::V0_3`].
    pub write_header: bool,
    /// The maximum nesting depth of Arrays and Objects (§7.2). The root
    /// container counts as depth 1; scalars don't count. Default
    /// [`DEFAULT_MAX_DEPTH`].
    pub max_depth: usize,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl EncodeOptions {
    /// The default options: target 0.4, header written, depth limit
    /// [`DEFAULT_MAX_DEPTH`].
    pub const fn new() -> Self {
        Self { target: EncodingTarget::V0_4, write_header: true, max_depth: DEFAULT_MAX_DEPTH }
    }

    /// Sets the encoding target.
    pub const fn target(mut self, target: EncodingTarget) -> Self {
        self.target = target;
        self
    }

    /// Sets whether a Document Header is written (target 0.4 only).
    pub const fn write_header(mut self, write_header: bool) -> Self {
        self.write_header = write_header;
        self
    }

    /// Sets the maximum nesting depth.
    pub const fn max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// The header bytes to write before a root value, if any.
    pub(crate) fn write_header_to(&self, out: &mut Vec<u8>) {
        if !self.write_header {
            return;
        }
        if let Some(revision) = self.target.revision() {
            out.push(HEADER);
            varuint::write(revision, out);
        }
    }
}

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

/// Encodes a [`SnowedValue`] into Snowed binary format with the default
/// [`EncodeOptions`]: target 0.4, so the output starts with the Document
/// Header `FE 01` (§7.3) and Binary, String, Decimal and UUID use the
/// `varuint` form (0x90–0x93). Use [`encode_with_options`] to suppress the
/// header or to write for 0.3 parsers.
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
    encode_with_options(value, &EncodeOptions::new())
}

/// Like [`encode`], with a caller-chosen maximum nesting depth. The root
/// container counts as depth 1; scalars don't count.
pub fn encode_with_max_depth(value: &SnowedValue, max_depth: usize) -> Result<Vec<u8>, EncodeError> {
    encode_with_options(value, &EncodeOptions::new().max_depth(max_depth))
}

/// Like [`encode`], with caller-chosen [`EncodeOptions`]: the encoding
/// target (§7.4), whether to write the Document Header (§7.3), and the
/// maximum nesting depth (§7.2).
///
/// The header, when written, comes once, before the root value. To write a
/// stream of several values, encode each one separately and concatenate the
/// results: each gets its own header (§7.1).
pub fn encode_with_options(value: &SnowedValue, options: &EncodeOptions) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::new();
    options.write_header_to(&mut out);
    append_value(value, &mut out, options.max_depth, options.target)?;
    Ok(out)
}

fn append_le64(v: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Appends `value` to `out`, never with a header. `remaining` is how many
/// more container levels may be opened; an Array or Object needs at least
/// one.
fn append_value(
    value: &SnowedValue,
    out: &mut Vec<u8>,
    remaining: usize,
    target: EncodingTarget,
) -> Result<(), EncodeError> {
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

        SnowedValue::Binary(bytes) => target.write_binary(BINARY, bytes, out),

        SnowedValue::String(s) => target.write_binary(STRING, s.as_bytes(), out),

        SnowedValue::Decimal(s) => {
            let canonical = canonical_decimal(s).ok_or_else(|| EncodeError::InvalidDecimal(s.clone()))?;
            target.write_binary(DECIMAL, canonical.as_bytes(), out);
        }

        SnowedValue::Uuid(bytes) => target.write_binary(UUID, bytes, out),

        SnowedValue::Array(elements) => {
            let remaining = remaining.checked_sub(1).ok_or(EncodeError::DepthLimitExceeded)?;
            out.push(0x40);
            for elem in elements {
                append_value(elem, out, remaining, target)?;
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
                append_value(key, out, inner, target)?;
                if !seen.insert(out[start..].to_vec()) {
                    return Err(EncodeError::DuplicateMapKey);
                }
                out.extend_from_slice(&[0x01, b'v']);
                append_value(val, out, inner, target)?;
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
                    append_value(val, out, remaining, target)?;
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
                    append_value(val, out, remaining, target)?;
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
/// and value (§5.11.1): target 0.4, no header, so a key read from either
/// Binary-family form compares equal to the same key in the other. No
/// depth limit: the key was already depth-checked as part of the value it
/// came from.
pub(crate) fn canonical_key(value: &SnowedValue) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::new();
    append_value(value, &mut out, usize::MAX, EncodingTarget::V0_4)?;
    Ok(out)
}
