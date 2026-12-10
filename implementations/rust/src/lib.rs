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
//! Implements spec v0.4.0-draft, except the draft Vector type (0x94), which
//! decodes as Binary for now.
//!
//! # Encoding targets and the Document Header (§7.3, §7.4)
//!
//! [`encode`] writes for target 0.4 by default: the output starts with the
//! Document Header `FE 01`, and Binary, String, Decimal and UUID use the
//! `varuint` form. [`EncodeOptions`] (with [`encode_with_options`], or
//! `snowed::serde::to_bytes_with_options` / `Serializer::with_options`)
//! suppresses the header or targets 0.3, for readers that haven't been
//! upgraded yet:
//!
//! ```
//! use snowed::{encode, encode_with_options, EncodeOptions, EncodingTarget, SnowedValue};
//!
//! let v = SnowedValue::Binary(vec![0xDE, 0xAD]);
//! assert_eq!(encode(&v).unwrap(), [0xFE, 0x01, 0x90, 0x02, 0xDE, 0xAD]);
//!
//! let no_header = EncodeOptions::new().write_header(false);
//! assert_eq!(encode_with_options(&v, &no_header).unwrap(), [0x90, 0x02, 0xDE, 0xAD]);
//!
//! // 0.3: fixed 8-byte lengths, never a header. A target can also be
//! // parsed from its version string; anything but "0.4" or "0.3" is an
//! // error, never a fallback.
//! let target: EncodingTarget = "0.3".parse().unwrap();
//! assert!("0.5".parse::<EncodingTarget>().is_err());
//! let for_0_3 = EncodeOptions::new().target(target);
//! assert_eq!(
//!     encode_with_options(&v, &for_0_3).unwrap(),
//!     [0x10, 0x02, 0, 0, 0, 0, 0, 0, 0, 0xDE, 0xAD],
//! );
//! ```
//!
//! The header is written once, before the root value; nothing nested ever
//! writes one. To write several values to one stream, encode each one
//! separately (or serialize each into the same serde `Serializer`): each
//! gets its own header (§7.1).
//!
//! # Decoding
//!
//! Decoders read both Binary-family forms, in any mix (§5.7.1):
//!
//! | Fixed length (legacy) | `varuint` length | Type |
//! |---|---|---|
//! | 0x10 | 0x90 | Binary |
//! | 0x11 | 0x91 | String |
//! | 0x12 | 0x92 | Decimal |
//! | 0x13 | 0x93 | UUID |
//! | 0x14–0x3F | 0x94–0xAF | unknown subtypes, read as Binary (0x94 Vector included, for now) |
//!
//! The fixed-length form has an 8-byte little-endian length. The `varuint`
//! form's length is a minimal unsigned LEB128 (§3.3); a non-minimal,
//! overflowing or truncated one is rejected with
//! [`DecodeError::NonMinimalVarUint`], [`DecodeError::VarUintOverflow`] or
//! [`DecodeError::UnexpectedEof`]. Both forms validate the same way (UTF-8
//! Strings, plain-notation Decimals, 16-byte UUIDs).
//!
//! Objects are 0x80–0x8F. Reserved type bytes (0xB0–0xDF, 0xF0–0xFD) and
//! Vector element types (0xE0–0xEF) never round down: anywhere a value is
//! expected they're [`DecodeError::ReservedType`] (§4.5). In an Object's
//! key-length position, every byte from 0x01 to 0xFF is still a key length.
//!
//! A document may start with a Document Header, `FE` and a `varuint`
//! revision, before the root value. Any revision is accepted and none
//! changes how the value is parsed; [`decode_document`] (or the serde
//! `Deserializer::header_revision`) tells you which one there was. 0xFE
//! anywhere else, including straight after a header, is
//! [`DecodeError::UnexpectedHeader`]. [`decode_prefix`] reads one value
//! (with its header) from the start of a buffer and says how many bytes it
//! took, to read a stream of several.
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
mod types;
mod value;
mod varuint;

pub use decode::{
    decode, decode_document, decode_prefix, decode_with_max_depth, DecodeError, Document, DEFAULT_MAX_DEPTH,
};
pub use encode::{
    encode, encode_with_max_depth, encode_with_options, EncodeError, EncodeOptions, EncodingTarget,
    ParseEncodingTargetError,
};
pub use value::SnowedValue;

#[cfg(feature = "serde")]
pub mod serde;
