//! Snowed binary serialization format — Rust implementation.
//!
//! `#![no_std]` compatible; requires only `alloc`.
//!
//! # Overview
//!
//! The primary type is [`SnowedValue`], which can represent any value in the
//! Snowed type system. Use [`encode`] to serialize and [`decode`] to
//! deserialize.
//!
//! # Object keys
//!
//! Keys are normalized to Unicode NFC on encode and decode (§6.1), and two
//! keys in one object that differ as written but are equal after
//! normalization are an error. The 1–255 byte key limit applies to the
//! normalized bytes. Pure-ASCII keys skip normalization.
//!
//! # `unicode-normalization` feature (default)
//!
//! Normalization uses the `unicode-normalization` crate, built without `std`.
//! `no_std` targets that can't afford its tables can disable default
//! features; every key that isn't pure ASCII is then an encode or decode
//! error ([`EncodeError::NonAsciiKeyWithoutNormalization`],
//! [`DecodeError::NonAsciiKeyWithoutNormalization`]) rather than a silent
//! mismatch.
//!
//! # Decimals
//!
//! [`SnowedValue::Decimal`] holds the decimal's text. [`encode`] rejects text
//! that isn't a finite decimal in plain notation (such as `"NaN"`, `"inf"`
//! or `"1e5"`) and writes the canonical form (§5.9).
//!
//! # `rust_decimal` feature
//!
//! Enable the `rust_decimal` feature to get `From<rust_decimal::Decimal>` and
//! `TryFrom<SnowedValue>` conversions for `rust_decimal::Decimal`. The
//! `TryFrom` conversion fails, rather than rounds, when the value can't be
//! held exactly (more than 28 fractional digits, or beyond ±7.9×10²⁸).

#![no_std]

extern crate alloc;

mod decode;
mod encode;
mod keys;
mod value;

pub use decode::{decode, decode_with_max_depth, DecodeError, DEFAULT_MAX_DEPTH};
pub use encode::{encode, encode_with_max_depth, EncodeError};
pub use value::SnowedValue;

#[cfg(feature = "serde")]
pub mod serde;
