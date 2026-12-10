use alloc::{
    collections::BTreeMap,
    string::String,
    vec::Vec,
};

/// A type-erased value in the Snowed binary format.
///
/// Covers every type defined in the Snowed spec v0.4.0-draft except the
/// Vector (0x94, planned for 0.5), which decodes as [`SnowedValue::Binary`] for now.
/// Unknown type bytes are decoded to the nearest base type as required by
/// §4.4. The Binary-family variants are the same value whichever form
/// (fixed-length 0x10–0x13 or `varuint` 0x90–0x93) they were read from;
/// the encoding target decides which form is written.
///
/// ## Decimal storage
///
/// `Decimal` stores its value as a canonical UTF-8 [`String`] matching the
/// rules in §5.9. No arithmetic is performed; the string is the wire
/// representation, so any valid value can be held. [`crate::encode`] rejects
/// text that isn't a finite decimal in plain notation (`"NaN"`, `"inf"`,
/// `"1e5"`, ...) and writes the canonical form. Enable the `rust_decimal`
/// feature to obtain `From<rust_decimal::Decimal>` and `TryFrom` conversions;
/// `TryFrom` fails rather than rounds when the value doesn't fit exactly.
///
/// ## DateTime storage
///
/// `DateTime` stores milliseconds since the Unix epoch (UTC) as an `f64`,
/// matching the wire representation directly. Positive = after epoch,
/// negative = before epoch.
///
/// ## Object key ordering
///
/// Keys in `Object` are stored in a [`BTreeMap`] so that iteration order is
/// deterministic and round-trip encoding produces lexicographically-sorted
/// keys, consistent with other Snowed implementations. Decoded keys are in
/// NFC (§6.1); keys you insert are normalized when encoded.
#[derive(Clone, Debug, PartialEq)]
pub enum SnowedValue {
    /// Null (0x00)
    Null,
    /// Boolean (0x02 / 0x03)
    Bool(bool),
    /// Signed 64-bit integer (0x04)
    Int64(i64),
    /// Unsigned 64-bit integer (0x05)
    UInt64(u64),
    /// IEEE 754 double-precision float (0x08)
    Float64(f64),
    /// Milliseconds since Unix epoch UTC, stored as f64 (0x09)
    DateTime(f64),
    /// Raw binary payload (0x90; fixed-length form 0x10)
    Binary(Vec<u8>),
    /// UTF-8 string (0x91; fixed-length form 0x11)
    String(String),
    /// Arbitrary-precision decimal, stored as a canonical string (0x92;
    /// fixed-length form 0x12)
    Decimal(String),
    /// UUID — exactly 16 bytes in RFC 4122 byte order (0x93; fixed-length
    /// form 0x13)
    Uuid([u8; 16]),
    /// Ordered sequence of values (0x40)
    Array(Vec<SnowedValue>),
    /// Key-Value Array (0x41, §5.11.1): a map whose keys are any Snowed
    /// values, as an ordered list of `(key, value)` pairs. Pair order is
    /// kept and re-encoded as is. Keys must be distinct by Snowed type and
    /// value; [`crate::encode`] and [`crate::decode`] reject duplicates.
    KeyValueArray(Vec<(SnowedValue, SnowedValue)>),
    /// Record with UTF-8 string keys (0x80)
    Object(BTreeMap<String, SnowedValue>),
}

// ────────────────────────────────────────────────────────────────────────────
// PartialEq for Float64 / DateTime
//
// The derived PartialEq uses f64's own PartialEq, which means NaN != NaN.
// That is intentional and correct here — we are comparing wire values, not
// semantic equality. Two NaN floats are not equal just as IEEE 754 specifies.
// ────────────────────────────────────────────────────────────────────────────

// ────────────────────────────────────────────────────────────────────────────
// rust_decimal conversions (optional feature)
// ────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "rust_decimal")]
mod rust_decimal_conversions {
    use super::SnowedValue;
    use alloc::string::ToString;
    use rust_decimal::Decimal;

    impl From<Decimal> for SnowedValue {
        fn from(d: Decimal) -> Self {
            SnowedValue::Decimal(canonical_decimal_string(d))
        }
    }

    /// Converts a Snowed decimal to a `rust_decimal::Decimal`, failing
    /// rather than rounding when the value can't be held exactly (§5.9):
    /// more than 28 fractional digits, or a magnitude beyond `Decimal::MAX`.
    impl TryFrom<SnowedValue> for Decimal {
        type Error = rust_decimal::Error;

        fn try_from(v: SnowedValue) -> Result<Self, Self::Error> {
            match v {
                SnowedValue::Decimal(s) => {
                    let canonical = crate::keys::canonical_decimal(&s).ok_or_else(|| {
                        rust_decimal::Error::ConversionTo(alloc::format!("invalid decimal {:?}", s))
                    })?;
                    let d = Decimal::from_str_exact(&canonical)?;
                    // Belt and braces: the parsed value must print back as
                    // the same canonical text, or it was rounded.
                    if canonical_decimal_string(d) != canonical {
                        return Err(rust_decimal::Error::ConversionTo(alloc::format!(
                            "{} can't be held exactly by rust_decimal::Decimal",
                            canonical
                        )));
                    }
                    Ok(d)
                }
                _ => Err(rust_decimal::Error::ConversionTo("non-Decimal SnowedValue".into())),
            }
        }
    }

    /// Produces a canonical Snowed decimal string from a `rust_decimal::Decimal`.
    ///
    /// Rules (§5.9):
    /// - Plain decimal notation, no exponent.
    /// - No trailing zeros after the decimal point.
    /// - No leading zeros before the decimal point (except `0.something`).
    /// - Zero and negative zero → `"0"`.
    pub(crate) fn canonical_decimal_string(d: Decimal) -> alloc::string::String {
        if d.is_zero() {
            return alloc::string::String::from("0");
        }
        // rust_decimal's `to_string` produces plain notation without exponents.
        // We still need to strip trailing zeros.
        let mut s = d.normalize().to_string();
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    }
}
