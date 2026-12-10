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
//! Implements spec v0.4.0-draft. Binary-family lengths (Binary, String,
//! Decimal, UUID, and unknown 0x14–0x3F) are minimal unsigned LEB128
//! `varuint`s (§3.3); decoding rejects a non-minimal, overflowing or
//! truncated length with [`DecodeError::NonMinimalVarUint`],
//! [`DecodeError::VarUintOverflow`] or [`DecodeError::UnexpectedEof`].
//!
//! Unknown type bytes round down to their base type (§4.4); the Object range
//! is 0x80–0x8F. Bytes 0x90–0xFE are reserved (§4.5): wherever a value is
//! expected they fail with [`DecodeError::ReservedType`] (and the serde
//! deserializer fails likewise), while as an Object key length they are
//! ordinary lengths (144–254 bytes).
//!
//! # Maps and records (§5.11.1)
//!
//! An Object (0x80) is a record, whose keys are field names. A Key-Value
//! Array (0x41, [`SnowedValue::KeyValueArray`]) is a map, whose keys are data
//! and may be any Snowed value. [`SnowedValue::Object`] always encodes as an
//! Object and [`SnowedValue::KeyValueArray`] as a Key-Value Array; decoding
//! keeps the two apart. Two pairs with keys equal by Snowed type and value
//! (Float64/DateTime by bit pattern, Decimal by canonical text, Arrays and
//! Objects by content) are an error on encode and decode.
//!
//! With the `serde` feature, structs are written as Objects and every map
//! (anything serialized through `serialize_map`, such as `HashMap` and
//! `BTreeMap`, with any key type, including `String`) as a Key-Value Array.
//! Map keys are ordinary values: String keys aren't normalized and have no
//! length limit. Typed decoding is lenient: maps read either form (an
//! Object's keys are given to the key type as strings), and structs read
//! either form (a Key-Value Array's keys must all be Strings; they're
//! normalized to NFC and two keys equal after normalization are an error).
//!
//! Two serde caveats:
//!
//! - `#[serde(flatten)]` makes serde serialize the struct through
//!   `serialize_map`, so a struct with a flattened field is written as a
//!   Key-Value Array with String keys. Record decoders in every
//!   implementation accept that, but untyped decoders see a map, not a record.
//! - Serde gives the deserializer no view of the target map, so a typed
//!   decode only catches keys that are equal on the wire. Keys that differ on
//!   the wire but are equal as the target key type (Int64 `1` and UInt64 `1`
//!   into a `BTreeMap<u64, _>`, Bool `false` and Int64 `0` into an `i64` key)
//!   aren't detected: the later value replaces the earlier one.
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
mod varuint;

pub use decode::{decode, decode_with_max_depth, DecodeError, DEFAULT_MAX_DEPTH};
pub use encode::{encode, encode_with_max_depth, EncodeError};
pub use value::SnowedValue;

#[cfg(feature = "serde")]
pub mod serde;
