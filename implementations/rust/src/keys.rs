//! Object key normalization (§6.1) and decimal canonicalization (§5.9)
//! shared by the value codec and the serde codec.

use alloc::string::String;

/// Why a key couldn't be normalized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "unicode-normalization", allow(dead_code))]
pub(crate) enum NormalizeError {
    /// The key isn't pure ASCII and the crate was built without the
    /// `unicode-normalization` feature.
    NonAsciiWithoutNormalization,
}

/// Converts `key` to NFC. Returns `Ok(None)` when the key is already in NFC
/// (always the case for pure-ASCII keys, which take a fast path), or
/// `Ok(Some(normalized))` when normalization changed it.
///
/// Without the `unicode-normalization` feature, every non-ASCII key is an
/// error: the crate can't tell whether it's in NFC.
#[inline]
pub(crate) fn normalize_key(key: &str) -> Result<Option<String>, NormalizeError> {
    if key.is_ascii() {
        return Ok(None);
    }
    normalize_non_ascii(key)
}

#[cfg(feature = "unicode-normalization")]
fn normalize_non_ascii(key: &str) -> Result<Option<String>, NormalizeError> {
    use unicode_normalization::{is_nfc_quick, IsNormalized, UnicodeNormalization};
    if is_nfc_quick(key.chars()) == IsNormalized::Yes {
        return Ok(None);
    }
    let normalized: String = key.nfc().collect();
    Ok(if normalized == key { None } else { Some(normalized) })
}

#[cfg(not(feature = "unicode-normalization"))]
fn normalize_non_ascii(_key: &str) -> Result<Option<String>, NormalizeError> {
    Err(NormalizeError::NonAsciiWithoutNormalization)
}

/// Returns the canonical form (§5.9) of a decimal in plain notation, or
/// `None` if `s` isn't one (see [`crate::decode::is_plain_decimal`]).
///
/// Canonical: no leading zeros before the point (except a lone `0`), no
/// trailing zeros after it, no trailing `.`, and negative zero is `"0"`.
pub(crate) fn canonical_decimal(s: &str) -> Option<String> {
    if !crate::decode::is_plain_decimal(s) {
        return None;
    }
    let (negative, unsigned) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (int, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let frac = frac.trim_end_matches('0');
    if int == "0" && frac.is_empty() {
        return Some(String::from("0"));
    }
    let mut out = String::with_capacity(s.len());
    if negative {
        out.push('-');
    }
    out.push_str(int);
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    Some(out)
}
