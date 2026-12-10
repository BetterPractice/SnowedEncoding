//! Serde round-trip tests for the Snowed serde feature.
//!
//! Run with: cargo test --features serde

#![allow(clippy::approx_constant)] // 3.14 is a wire-format test value, not an approximation of PI

use serde::{Deserialize, Serialize};
use snowed::serde::{from_bytes, to_bytes_with_options, DATETIME_TOKEN, DECIMAL_TOKEN, UUID_TOKEN};
use snowed::EncodeOptions;

/// Serializes with the defaults (target 0.4) but no Document Header, so
/// tests about a value's own bytes needn't skip `FE 01`. The header itself is
/// tested in the `header` module.
fn to_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, snowed::serde::SerError> {
    to_bytes_with_options(value, &EncodeOptions::new().write_header(false))
}

// ── Primitives ─────────────────────────────────────────────────────────────────

#[test]
fn bool_false() {
    let bytes = to_bytes(&false).unwrap();
    assert_eq!(bytes, [0x02]);
    let v: bool = from_bytes(&bytes).unwrap();
    assert!(!v);
}

#[test]
fn bool_true() {
    let bytes = to_bytes(&true).unwrap();
    assert_eq!(bytes, [0x03]);
    let v: bool = from_bytes(&bytes).unwrap();
    assert!(v);
}

#[test]
fn i64_roundtrip() {
    let bytes = to_bytes(&-42i64).unwrap();
    assert_eq!(bytes[0], 0x04);
    let v: i64 = from_bytes(&bytes).unwrap();
    assert_eq!(v, -42);
}

#[test]
fn u64_roundtrip() {
    let bytes = to_bytes(&9_999_999u64).unwrap();
    assert_eq!(bytes[0], 0x05);
    let v: u64 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 9_999_999);
}

#[test]
fn f64_roundtrip() {
    let bytes = to_bytes(&3.14f64).unwrap();
    assert_eq!(bytes[0], 0x08);
    let v: f64 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 3.14);
}

#[test]
fn str_roundtrip() {
    let bytes = to_bytes("hello").unwrap();
    assert_eq!(bytes[0], 0x91);
    let v: String = from_bytes(&bytes).unwrap();
    assert_eq!(v, "hello");
}

#[test]
fn bytes_roundtrip() {
    let input: &[u8] = &[0xDE, 0xAD, 0xBE, 0xEF];
    let bytes = to_bytes(serde_bytes::Bytes::new(input)).unwrap();
    assert_eq!(bytes[0], 0x90);
    let v: serde_bytes::ByteBuf = from_bytes(&bytes).unwrap();
    assert_eq!(v.as_slice(), input);
}

#[test]
fn null_from_none() {
    let v: Option<i64> = None;
    let bytes = to_bytes(&v).unwrap();
    assert_eq!(bytes, [0x00]);
    let back: Option<i64> = from_bytes(&bytes).unwrap();
    assert!(back.is_none());
}

#[test]
fn some_roundtrip() {
    let v: Option<i64> = Some(42);
    let bytes = to_bytes(&v).unwrap();
    let back: Option<i64> = from_bytes(&bytes).unwrap();
    assert_eq!(back, Some(42));
}

// ── Struct / Object ────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Point {
    x: i64,
    y: i64,
}

#[test]
fn struct_roundtrip() {
    let p = Point { x: 10, y: -5 };
    let bytes = to_bytes(&p).unwrap();
    assert_eq!(bytes[0], 0x80); // Object
    let back: Point = from_bytes(&bytes).unwrap();
    assert_eq!(back, p);
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Outer {
    name: String,
    inner: Point,
    count: u64,
}

#[test]
fn nested_struct_roundtrip() {
    let v = Outer {
        name: "test".to_string(),
        inner: Point { x: 1, y: 2 },
        count: 99,
    };
    let bytes = to_bytes(&v).unwrap();
    let back: Outer = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

// ── Option field ───────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct MaybeVal {
    val: Option<i64>,
}

#[test]
fn option_none_field() {
    let v = MaybeVal { val: None };
    let bytes = to_bytes(&v).unwrap();
    let back: MaybeVal = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

#[test]
fn option_some_field() {
    let v = MaybeVal { val: Some(7) };
    let bytes = to_bytes(&v).unwrap();
    let back: MaybeVal = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

// ── Array / Vec ────────────────────────────────────────────────────────────────

#[test]
fn vec_roundtrip() {
    let v = vec![1i64, 2, 3, -99];
    let bytes = to_bytes(&v).unwrap();
    assert_eq!(bytes[0], 0x40); // Array
    let back: Vec<i64> = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

#[test]
fn nested_vec_roundtrip() {
    let v: Vec<Vec<i64>> = vec![vec![1, 2], vec![3, 4]];
    let bytes = to_bytes(&v).unwrap();
    let back: Vec<Vec<i64>> = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

// ── Enum variants ──────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Color {
    Red,
    Green,
    Blue,
}

#[test]
fn unit_variant_roundtrip() {
    for c in [Color::Red, Color::Green, Color::Blue] {
        let bytes = to_bytes(&c).unwrap();
        assert_eq!(bytes[0], 0x91); // String
        let back: Color = from_bytes(&bytes).unwrap();
        assert_eq!(back, c);
    }
}

// ── Special Snowed types via newtypes ──────────────────────────────────────────

// --- DateTime ---

struct SnowedDateTime(f64);

impl Serialize for SnowedDateTime {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_newtype_struct(DATETIME_TOKEN, &self.0)
    }
}

impl<'de> Deserialize<'de> for SnowedDateTime {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = SnowedDateTime;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("DateTime f64")
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(SnowedDateTime(v))
            }
        }
        d.deserialize_newtype_struct(DATETIME_TOKEN, V)
    }
}

#[test]
fn datetime_roundtrip() {
    let dt = SnowedDateTime(1_700_000_000_000.0);
    let bytes = to_bytes(&dt).unwrap();
    assert_eq!(bytes[0], 0x09); // DateTime
    let back: SnowedDateTime = from_bytes(&bytes).unwrap();
    assert_eq!(back.0, dt.0);
}

// --- Decimal ---

struct SnowedDecimal(String);

impl Serialize for SnowedDecimal {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_newtype_struct(DECIMAL_TOKEN, self.0.as_str())
    }
}

impl<'de> Deserialize<'de> for SnowedDecimal {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = SnowedDecimal;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("Decimal str")
            }
            fn visit_borrowed_str<E: serde::de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(SnowedDecimal(v.to_owned()))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(SnowedDecimal(v.to_owned()))
            }
        }
        d.deserialize_newtype_struct(DECIMAL_TOKEN, V)
    }
}

#[test]
fn decimal_roundtrip() {
    let d = SnowedDecimal("3.14159".to_owned());
    let bytes = to_bytes(&d).unwrap();
    assert_eq!(bytes[0], 0x92); // Decimal
    let back: SnowedDecimal = from_bytes(&bytes).unwrap();
    assert_eq!(back.0, "3.14159");
}

// --- UUID ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct SnowedUuid([u8; 16]);

impl Serialize for SnowedUuid {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_newtype_struct(UUID_TOKEN, serde_bytes::Bytes::new(&self.0))
    }
}

impl<'de> Deserialize<'de> for SnowedUuid {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = SnowedUuid;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("16-byte UUID")
            }
            fn visit_borrowed_bytes<E: serde::de::Error>(self, v: &'de [u8]) -> Result<Self::Value, E> {
                v.try_into().map(SnowedUuid).map_err(|_| E::custom("expected 16 bytes"))
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                v.try_into().map(SnowedUuid).map_err(|_| E::custom("expected 16 bytes"))
            }
        }
        d.deserialize_newtype_struct(UUID_TOKEN, V)
    }
}

#[test]
fn uuid_roundtrip() {
    let uuid_bytes: [u8; 16] = [
        0x6b, 0xa7, 0xb8, 0x10, 0x9d, 0xad, 0x11, 0xd1,
        0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8,
    ];
    let u = SnowedUuid(uuid_bytes);
    let bytes = to_bytes(&u).unwrap();
    assert_eq!(bytes[0], 0x93); // UUID
    let back: SnowedUuid = from_bytes(&bytes).unwrap();
    assert_eq!(back.0, uuid_bytes);
}

// ── UUID_TOKEN: wrong inner type gives error ───────────────────────────────────

struct BadUuid;

impl Serialize for BadUuid {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        // Pass an i64 instead of bytes — should produce an error.
        s.serialize_newtype_struct(UUID_TOKEN, &42i64)
    }
}

#[test]
fn uuid_wrong_inner_type_errors() {
    assert!(to_bytes(&BadUuid).is_err());
}

// ── Small integer and float types ─────────────────────────────────────────────

#[test]
fn i8_roundtrip() {
    let bytes = to_bytes(&-5i8).unwrap();
    assert_eq!(bytes[0], 0x04);
    let v: i8 = from_bytes(&bytes).unwrap();
    assert_eq!(v, -5);
}

#[test]
fn i16_roundtrip() {
    let bytes = to_bytes(&1000i16).unwrap();
    assert_eq!(bytes[0], 0x04);
    let v: i16 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 1000);
}

#[test]
fn i32_roundtrip() {
    let bytes = to_bytes(&-100_000i32).unwrap();
    assert_eq!(bytes[0], 0x04);
    let v: i32 = from_bytes(&bytes).unwrap();
    assert_eq!(v, -100_000);
}

#[test]
fn u8_roundtrip() {
    let bytes = to_bytes(&255u8).unwrap();
    assert_eq!(bytes[0], 0x05);
    let v: u8 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 255);
}

#[test]
fn u16_roundtrip() {
    let bytes = to_bytes(&60_000u16).unwrap();
    assert_eq!(bytes[0], 0x05);
    let v: u16 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 60_000);
}

#[test]
fn u32_roundtrip() {
    let bytes = to_bytes(&3_000_000_000u32).unwrap();
    assert_eq!(bytes[0], 0x05);
    let v: u32 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 3_000_000_000);
}

#[test]
fn f32_roundtrip() {
    // f32 is widened to f64 on the wire; round-trips exactly for values
    // representable in f32 (like 1.5).
    let bytes = to_bytes(&1.5f32).unwrap();
    assert_eq!(bytes[0], 0x08);
    let v: f32 = from_bytes(&bytes).unwrap();
    assert_eq!(v, 1.5f32);
}

// ── char ───────────────────────────────────────────────────────────────────────

#[test]
fn char_roundtrip() {
    let bytes = to_bytes(&'Z').unwrap();
    assert_eq!(bytes[0], 0x91); // String
    let v: char = from_bytes(&bytes).unwrap();
    assert_eq!(v, 'Z');
}

#[test]
fn char_unicode_roundtrip() {
    let bytes = to_bytes(&'🌨').unwrap();
    assert_eq!(bytes[0], 0x91);
    let v: char = from_bytes(&bytes).unwrap();
    assert_eq!(v, '🌨');
}

#[test]
fn error_char_empty_string() {
    let bytes = to_bytes("").unwrap();
    assert!(from_bytes::<char>(&bytes).is_err());
}

#[test]
fn error_char_multi_char_string() {
    let bytes = to_bytes("ab").unwrap();
    assert!(from_bytes::<char>(&bytes).is_err());
}

// ── unit / unit_struct ────────────────────────────────────────────────────────

#[test]
fn unit_roundtrip() {
    let bytes = to_bytes(&()).unwrap();
    assert_eq!(bytes, [0x00]);
    let _: () = from_bytes(&bytes).unwrap();
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct UnitStruct;

#[test]
fn unit_struct_roundtrip() {
    let bytes = to_bytes(&UnitStruct).unwrap();
    assert_eq!(bytes, [0x00]);
    let back: UnitStruct = from_bytes(&bytes).unwrap();
    assert_eq!(back, UnitStruct);
}

// ── Tuple / tuple struct / tuple variant ──────────────────────────────────────

#[test]
fn tuple_roundtrip() {
    let t = (-1i64, true, "hi".to_string());
    let bytes = to_bytes(&t).unwrap();
    assert_eq!(bytes[0], 0x40); // Array
    let back: (i64, bool, String) = from_bytes(&bytes).unwrap();
    assert_eq!(back, t);
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Pair(i64, bool);

#[test]
fn tuple_struct_roundtrip() {
    let p = Pair(7, false);
    let bytes = to_bytes(&p).unwrap();
    assert_eq!(bytes[0], 0x40); // Array
    let back: Pair = from_bytes(&bytes).unwrap();
    assert_eq!(back, p);
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Tagged {
    Point(i64, i64),
}

#[test]
fn tuple_variant_roundtrip() {
    let v = Tagged::Point(3, 4);
    let bytes = to_bytes(&v).unwrap();
    assert_eq!(bytes[0], 0x80); // outer Object: { "Point": [3, 4] }
    let back: Tagged = from_bytes(&bytes).unwrap();
    assert_eq!(back, v);
}

// ── Newtype variant ───────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Wrapper {
    Int(i64),
    Text(String),
}

#[test]
fn newtype_variant_roundtrip() {
    for v in [Wrapper::Int(42), Wrapper::Text("hello".into())] {
        let bytes = to_bytes(&v).unwrap();
        assert_eq!(bytes[0], 0x80); // Object: { "Int": 42 } or { "Text": "hello" }
        let back: Wrapper = from_bytes(&bytes).unwrap();
        assert_eq!(back, v);
    }
}

// ── Struct variant ────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Shape {
    Circle { radius: f64 },
    Rect { width: f64, height: f64 },
}

#[test]
fn struct_variant_roundtrip() {
    for v in [
        Shape::Circle { radius: 2.5 },
        Shape::Rect { width: 10.0, height: 4.0 },
    ] {
        let bytes = to_bytes(&v).unwrap();
        assert_eq!(bytes[0], 0x80); // outer Object: { "Circle": { "radius": 2.5 } }
        let back: Shape = from_bytes(&bytes).unwrap();
        assert_eq!(back, v);
    }
}

// ── Map (serialize_map / deserialize_map) ─────────────────────────────────────

#[test]
fn btreemap_roundtrip() {
    use std::collections::BTreeMap;
    let mut m = BTreeMap::new();
    m.insert("alpha".to_string(), 1i64);
    m.insert("beta".to_string(), -2i64);
    let bytes = to_bytes(&m).unwrap();
    assert_eq!(bytes[0], 0x41); // Key-Value Array: maps aren't records (§5.11.1)
    let back: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
    assert_eq!(back, m);
}

/// A struct with one field named at run time, for field names that
/// `#[serde(rename)]` can't build.
struct OneField(&'static str);

impl Serialize for OneField {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("OneField", 1)?;
        st.serialize_field(self.0, &1i64)?;
        st.end()
    }
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

// ── Serializer error: key exceeds 255 bytes ───────────────────────────────────

#[test]
fn error_key_too_long() {
    assert!(to_bytes(&OneField(leak("x".repeat(256)))).is_err());
}

#[test]
fn map_string_key_has_no_length_limit() {
    use std::collections::BTreeMap;
    let m = BTreeMap::from([("x".repeat(256), 0i64)]);
    let back: BTreeMap<String, i64> = from_bytes(&to_bytes(&m).unwrap()).unwrap();
    assert_eq!(back, m);
}

// ── Serializer error: empty key ───────────────────────────────────────────────

#[test]
fn map_empty_string_key_is_a_value() {
    use std::collections::BTreeMap;
    let m = BTreeMap::from([(String::new(), 0i64)]);
    let back: BTreeMap<String, i64> = from_bytes(&to_bytes(&m).unwrap()).unwrap();
    assert_eq!(back, m);
}

#[derive(Serialize)]
struct EmptyField {
    #[serde(rename = "")]
    x: i64,
}

#[test]
fn error_empty_field_key() {
    assert!(to_bytes(&EmptyField { x: 1 }).is_err());
}

// ── Deserializer validation ───────────────────────────────────────────────────

#[test]
fn error_invalid_decimal() {
    for payload in ["abc", "1e5", ""] {
        let mut bytes = vec![0x92u8];
        bytes.push(payload.len() as u8); // varuint: one byte below 128
        bytes.extend_from_slice(payload.as_bytes());
        assert!(from_bytes::<SnowedDecimal>(&bytes).is_err(), "payload {payload:?}");
    }
}

#[test]
fn error_length_near_int32_max() {
    // varuint 0x7FFFFFFF, far more than the input holds.
    let bytes = [0x90u8, 0xFF, 0xFF, 0xFF, 0xFF, 0x07];
    assert!(from_bytes::<serde_bytes::ByteBuf>(&bytes).is_err());
}

#[test]
fn varuint_lengths() {
    // Minimal varuint lengths on encode (§3.3).
    assert_eq!(to_bytes(&"hello").unwrap(), [0x91, 0x05, b'h', b'e', b'l', b'l', b'o']);
    let long = "x".repeat(200);
    let bytes = to_bytes(&long).unwrap();
    assert_eq!(&bytes[..3], &[0x91, 0xC8, 0x01]);
    assert_eq!(from_bytes::<String>(&bytes).unwrap(), long);
    let blob = serde_bytes::ByteBuf::from(vec![1u8; 16_384]);
    let bytes = to_bytes(&blob).unwrap();
    assert_eq!(&bytes[..4], &[0x90, 0x80, 0x80, 0x01]);
    assert_eq!(from_bytes::<serde_bytes::ByteBuf>(&bytes).unwrap(), blob);
}

#[test]
fn error_bad_varuint_lengths() {
    // Non-minimal.
    assert!(from_bytes::<String>(&[0x91, 0x81, 0x00, b'a']).is_err());
    assert!(from_bytes::<String>(&[0x91, 0x80, 0x00]).is_err());
    assert!(from_bytes::<serde_bytes::ByteBuf>(&[0x90, 0x80, 0x00]).is_err());
    // Overflow.
    let mut bytes = vec![0x90u8];
    bytes.extend_from_slice(&[0xFF; 9]);
    bytes.push(0x02);
    assert!(from_bytes::<serde_bytes::ByteBuf>(&bytes).is_err());
    // Truncated.
    assert!(from_bytes::<String>(&[0x91, 0x80]).is_err());
    // Skipped values are checked too.
    #[derive(Debug, Deserialize)]
    struct Empty {}
    assert!(from_bytes::<Empty>(&[0x80, 0x01, b'x', 0x90, 0x80, 0x00, 0x00]).is_err());
}

fn nested_arrays(depth: usize) -> Vec<u8> {
    let mut bytes = vec![0x40u8; depth];
    bytes.extend(std::iter::repeat_n(0xFFu8, depth));
    bytes
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Nest(Vec<Nest>);

/// `depth` nested arrays: `Nest(vec![Nest(vec![...])])`.
fn nest(depth: usize) -> Nest {
    let mut n = Nest(vec![]);
    for _ in 1..depth {
        n = Nest(vec![n]);
    }
    n
}

/// A recursive struct reached through `Box`, so each level is one Object.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Node {
    child: Option<Box<Node>>,
}

fn node(depth: usize) -> Node {
    let mut n = Node { child: None };
    for _ in 1..depth {
        n = Node { child: Some(Box::new(n)) };
    }
    n
}

#[test]
fn depth_limit() {
    assert!(from_bytes::<Nest>(&nested_arrays(64)).is_ok());
    assert!(from_bytes::<Nest>(&nested_arrays(65)).is_err());
    // Skipped values are depth-limited too.
    let mut bytes = vec![0x80u8, 0x01, b'x'];
    bytes.extend(nested_arrays(64));
    bytes.push(0x00);
    assert!(from_bytes::<serde::de::IgnoredAny>(&bytes).is_err());
}

#[test]
fn depth_limit_configurable() {
    use serde::Deserialize as _;
    let bytes = nested_arrays(3);
    let mut de = snowed::serde::Deserializer::with_max_depth(&bytes, 2);
    assert!(Nest::deserialize(&mut de).is_err());
}

#[test]
fn serialize_depth_limit_allows_max_depth() {
    let bytes = to_bytes(&nest(64)).unwrap();
    assert_eq!(bytes, nested_arrays(64));
    assert_eq!(from_bytes::<Nest>(&bytes).unwrap(), nest(64));
    let bytes = to_bytes(&node(64)).unwrap();
    assert_eq!(from_bytes::<Node>(&bytes).unwrap(), node(64));
}

#[test]
fn serialize_depth_limit_exceeded() {
    assert!(to_bytes(&nest(65)).is_err());
    assert!(to_bytes(&node(65)).is_err());
    // A map counts as a container.
    let mut m = std::collections::BTreeMap::new();
    m.insert("x".to_string(), nest(64));
    assert!(to_bytes(&m).is_err());
}

#[test]
fn serialize_depth_limit_configurable() {
    use serde::Serialize as _;
    let mut ser = snowed::serde::Serializer::with_max_depth(3);
    assert!(nest(3).serialize(&mut ser).is_ok());
    let mut ser = snowed::serde::Serializer::with_max_depth(3);
    assert!(nest(4).serialize(&mut ser).is_err());

    let mut ser = snowed::serde::Serializer::with_max_depth(100);
    node(100).serialize(&mut ser).unwrap();
    let bytes = ser.into_bytes();
    let mut de = snowed::serde::Deserializer::with_max_depth(&bytes, 100);
    assert_eq!(Node::deserialize(&mut de).unwrap(), node(100));
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Variants {
    Tuple(Vec<i64>, i64),
    Struct { inner: Vec<i64>, n: i64 },
    Newtype(Vec<i64>),
}

#[test]
fn variants_count_both_containers() {
    use serde::Serialize as _;
    // `{ "Tuple": [[1], 2] }` is three containers deep.
    let v = Variants::Tuple(vec![1], 2);
    let mut ser = snowed::serde::Serializer::with_max_depth(3);
    assert!(v.serialize(&mut ser).is_ok());
    let mut ser = snowed::serde::Serializer::with_max_depth(2);
    assert!(v.serialize(&mut ser).is_err());
    // `{ "Struct": { "inner": [1], "n": 2 } }` is three too.
    let v = Variants::Struct { inner: vec![1], n: 2 };
    let mut ser = snowed::serde::Serializer::with_max_depth(3);
    assert!(v.serialize(&mut ser).is_ok());
    let mut ser = snowed::serde::Serializer::with_max_depth(2);
    assert!(v.serialize(&mut ser).is_err());
}

#[test]
fn variants_with_container_fields_roundtrip() {
    // Regression: the outer `{ variant: ... }` object used to be closed by
    // the first nested container's end, corrupting the output.
    for v in [
        Variants::Tuple(vec![1], 2),
        Variants::Struct { inner: vec![1], n: 2 },
        Variants::Newtype(vec![1, 2]),
    ] {
        let bytes = to_bytes(&v).unwrap();
        assert_eq!(from_bytes::<Variants>(&bytes).unwrap(), v);
    }
}

// ── Ignored / unknown fields (exercises skip_value / deserialize_ignored_any) ─

#[derive(Serialize)]
struct Full {
    x: i64,
    y: i64,
    extra: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Partial {
    x: i64,
    y: i64,
}

#[test]
fn ignored_field_skipped() {
    let full = Full { x: 1, y: 2, extra: "ignore me".into() };
    let bytes = to_bytes(&full).unwrap();
    let back: Partial = from_bytes(&bytes).unwrap();
    assert_eq!(back, Partial { x: 1, y: 2 });
}

// ── Interop: serde output matches SnowedValue encode output ───────────────────

#[test]
fn serde_bytes_match_snowed_value_encode() {
    use snowed::{encode, SnowedValue};
    use std::collections::BTreeMap;

    let p = Point { x: 7, y: -3 };
    let serde_bytes = snowed::serde::to_bytes(&p).unwrap();

    let mut map = BTreeMap::new();
    map.insert("x".to_string(), SnowedValue::Int64(7));
    map.insert("y".to_string(), SnowedValue::Int64(-3));
    let value_bytes = encode(&SnowedValue::Object(map)).unwrap();

    assert_eq!(serde_bytes, value_bytes);
}

// ── Key normalization (§6.1) ──────────────────────────────────────────────────

const NFC_E_ACUTE: &str = "\u{E9}"; // é, precomposed
const NFD_E_ACUTE: &str = "e\u{301}"; // e + combining acute

/// Bytes of an Object whose keys are given raw and whose values are Int64.
fn object_with_raw_keys(entries: &[(&[u8], i64)]) -> Vec<u8> {
    let mut bytes = vec![0x80u8];
    for (key, value) in entries {
        bytes.push(key.len() as u8);
        bytes.extend_from_slice(key);
        bytes.push(0x04);
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.push(0x00);
    bytes
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct NfcField {
    #[serde(rename = "\u{E9}")]
    e: i64,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct NfdField {
    #[serde(rename = "e\u{301}")]
    e: i64,
}

#[cfg(feature = "unicode-normalization")]
#[derive(Serialize, Debug)]
struct CollidingFields {
    #[serde(rename = "\u{E9}")]
    a: i64,
    #[serde(rename = "e\u{301}")]
    b: i64,
}

#[cfg(feature = "unicode-normalization")]
mod normalization {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn nfd_key_matches_nfc_field() {
        let bytes = object_with_raw_keys(&[(NFD_E_ACUTE.as_bytes(), 7)]);
        assert_eq!(from_bytes::<NfcField>(&bytes).unwrap(), NfcField { e: 7 });
    }

    #[test]
    fn nfc_key_matches_field_declared_nfd() {
        let bytes = object_with_raw_keys(&[(NFC_E_ACUTE.as_bytes(), 7)]);
        assert_eq!(from_bytes::<NfdField>(&bytes).unwrap(), NfdField { e: 7 });
    }

    #[test]
    fn field_declared_nfd_encodes_as_nfc() {
        let bytes = to_bytes(&NfdField { e: 7 }).unwrap();
        assert_eq!(bytes, object_with_raw_keys(&[(NFC_E_ACUTE.as_bytes(), 7)]));
    }

    #[test]
    fn nfd_map_key_decodes_as_nfc() {
        let bytes = object_with_raw_keys(&[(NFD_E_ACUTE.as_bytes(), 7)]);
        let map: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
        assert_eq!(map, BTreeMap::from([(NFC_E_ACUTE.to_string(), 7)]));
    }

    #[test]
    fn decode_nfc_and_nfd_forms_collide() {
        for order in [[NFC_E_ACUTE, NFD_E_ACUTE], [NFD_E_ACUTE, NFC_E_ACUTE]] {
            let bytes = object_with_raw_keys(&[(order[0].as_bytes(), 1), (order[1].as_bytes(), 2)]);
            assert!(from_bytes::<BTreeMap<String, i64>>(&bytes).is_err());
            assert!(from_bytes::<NfcField>(&bytes).is_err());
        }
        // ASCII "K" collides with U+212A KELVIN SIGN.
        let bytes = object_with_raw_keys(&[(b"K", 1), ("\u{212A}".as_bytes(), 2)]);
        assert!(from_bytes::<BTreeMap<String, i64>>(&bytes).is_err());
    }

    #[test]
    fn decode_raw_identical_duplicates_follow_serde() {
        // Not a collision: maps keep the last value...
        let bytes = object_with_raw_keys(&[(NFD_E_ACUTE.as_bytes(), 1), (NFD_E_ACUTE.as_bytes(), 2)]);
        let map: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
        assert_eq!(map, BTreeMap::from([(NFC_E_ACUTE.to_string(), 2)]));
    }

    #[test]
    fn encode_nfc_and_nfd_forms_collide() {
        let err = to_bytes(&CollidingFields { a: 1, b: 2 }).unwrap_err();
        assert!(err.to_string().contains("collide"), "{err}");
    }

    #[test]
    fn map_string_keys_are_not_normalized() {
        // Map keys are values (§5.11.1): NFC and NFD forms are distinct keys.
        let map = BTreeMap::from([(NFC_E_ACUTE.to_string(), 1), (NFD_E_ACUTE.to_string(), 2)]);
        let back: BTreeMap<String, i64> = from_bytes(&to_bytes(&map).unwrap()).unwrap();
        assert_eq!(back, map);
        let map = BTreeMap::from([("K".to_string(), 1), ("\u{212A}".to_string(), 2)]);
        let back: BTreeMap<String, i64> = from_bytes(&to_bytes(&map).unwrap()).unwrap();
        assert_eq!(back, map);
    }

    #[test]
    fn encode_key_length_judged_after_normalization() {
        // 300 bytes as written, 200 in NFC.
        let bytes = to_bytes(&OneField(leak(NFD_E_ACUTE.repeat(100)))).unwrap();
        let back: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
        assert_eq!(back, BTreeMap::from([(NFC_E_ACUTE.repeat(100), 1)]));
        // 255 bytes as written, 510 in NFC.
        assert!(to_bytes(&OneField(leak("\u{958}".repeat(85)))).is_err());
    }

    #[test]
    fn decode_key_that_grows_past_255_bytes() {
        // 255 bytes on the wire, 510 in NFC: a decode error (§6.1).
        let raw = "\u{958}".repeat(85);
        assert_eq!(raw.len(), 255);
        let bytes = object_with_raw_keys(&[(raw.as_bytes(), 1)]);
        assert!(from_bytes::<BTreeMap<String, i64>>(&bytes).is_err());
        assert!(from_bytes::<NfcField>(&bytes).is_err());
    }

    #[test]
    fn decode_key_that_shrinks_under_nfc() {
        // 255 bytes on the wire, 170 in NFC.
        let raw = NFD_E_ACUTE.repeat(85);
        assert_eq!(raw.len(), 255);
        let map: BTreeMap<String, i64> = from_bytes(&object_with_raw_keys(&[(raw.as_bytes(), 1)])).unwrap();
        assert_eq!(map, BTreeMap::from([(NFC_E_ACUTE.repeat(85), 1)]));
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum Accent {
        #[serde(rename = "e\u{301}")]
        E(i64),
    }

    #[test]
    fn enum_variant_keys_are_normalized() {
        let bytes = to_bytes(&Accent::E(3)).unwrap();
        assert_eq!(bytes, object_with_raw_keys(&[(NFC_E_ACUTE.as_bytes(), 3)]));
        assert_eq!(from_bytes::<Accent>(&bytes).unwrap(), Accent::E(3));
    }
}

#[cfg(not(feature = "unicode-normalization"))]
mod without_normalization {
    use super::*;

    #[test]
    fn non_ascii_keys_are_errors() {
        assert!(to_bytes(&NfcField { e: 1 }).is_err());
        assert!(to_bytes(&NfdField { e: 1 }).is_err());
        for key in [NFC_E_ACUTE, NFD_E_ACUTE] {
            let bytes = object_with_raw_keys(&[(key.as_bytes(), 7)]);
            assert!(from_bytes::<NfcField>(&bytes).is_err());
            assert!(from_bytes::<std::collections::BTreeMap<String, i64>>(&bytes).is_err());
        }
    }
}

// ── Decimal encoding (§5.9) ───────────────────────────────────────────────────

#[test]
fn error_encode_non_finite_or_invalid_decimal() {
    for text in ["NaN", "sNaN", "Infinity", "-Infinity", "inf", "abc", "1e5", ""] {
        assert!(to_bytes(&SnowedDecimal(text.to_owned())).is_err(), "text {text:?}");
    }
}

#[test]
fn encode_writes_canonical_decimal() {
    for (text, canonical) in [("1.50", "1.5"), ("-0", "0"), ("007.0", "7"), ("0.010", "0.01")] {
        let bytes = to_bytes(&SnowedDecimal(text.to_owned())).unwrap();
        let back: SnowedDecimal = from_bytes(&bytes).unwrap();
        assert_eq!(back.0, canonical, "text {text:?}");
    }
}

// ── Sentinel in value position (§5.12) ────────────────────────────────────────

use snowed::{decode, SnowedValue};
use std::collections::BTreeMap;

/// `{"x": 1, "dangling": <Sentinel>}`: the Sentinel ends the object and the
/// dangling key is discarded.
fn object_ending_in_sentinel() -> Vec<u8> {
    let mut bytes = vec![0x80u8, 0x01, b'x', 0x04];
    bytes.extend_from_slice(&1i64.to_le_bytes());
    bytes.push(8);
    bytes.extend_from_slice(b"dangling");
    bytes.push(0xFF);
    bytes
}

#[derive(Deserialize, Debug, PartialEq)]
struct JustX {
    x: i64,
}

#[test]
fn sentinel_in_value_position_ends_struct() {
    assert_eq!(from_bytes::<JustX>(&object_ending_in_sentinel()).unwrap(), JustX { x: 1 });
    // Matches the value decoder.
    let mut expected = BTreeMap::new();
    expected.insert("x".to_string(), SnowedValue::Int64(1));
    assert_eq!(decode(&object_ending_in_sentinel()).unwrap(), SnowedValue::Object(expected));
}

#[test]
fn sentinel_in_value_position_ends_map() {
    let map: std::collections::HashMap<String, i64> = from_bytes(&object_ending_in_sentinel()).unwrap();
    assert_eq!(map, std::collections::HashMap::from([("x".to_string(), 1)]));
    // Only a dangling key: an empty map.
    let map: BTreeMap<String, i64> = from_bytes(&[0x80, 0x01, b'z', 0xFF]).unwrap();
    assert!(map.is_empty());
}

#[test]
fn sentinel_in_value_position_in_skipped_object() {
    // {"x": 1, "extra": {"x": 1, "dangling": <Sentinel>}, "y": 2} into a
    // struct without "extra": the skipped object ends at its Sentinel.
    #[derive(Deserialize, Debug, PartialEq)]
    struct XY {
        x: i64,
        y: i64,
    }
    let mut bytes = vec![0x80u8, 0x01, b'x', 0x04];
    bytes.extend_from_slice(&1i64.to_le_bytes());
    bytes.push(5);
    bytes.extend_from_slice(b"extra");
    bytes.extend_from_slice(&object_ending_in_sentinel());
    bytes.extend_from_slice(&[0x01, b'y', 0x04]);
    bytes.extend_from_slice(&2i64.to_le_bytes());
    bytes.push(0x00);
    assert_eq!(from_bytes::<XY>(&bytes).unwrap(), XY { x: 1, y: 2 });
}

// ── Duplicate keys on encode (§5.12) ──────────────────────────────────────────

/// Writes the same field name twice, as a buggy hand-written impl might.
struct TwiceStruct(&'static str);

impl Serialize for TwiceStruct {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Twice", 2)?;
        st.serialize_field(self.0, &1i64)?;
        st.serialize_field(self.0, &2i64)?;
        st.end()
    }
}

/// A map with `n` distinct keys followed by a repeat of key `repeat`.
struct TwiceMap {
    n: usize,
    repeat: usize,
}

impl Serialize for TwiceMap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = s.serialize_map(None)?;
        for i in 0..self.n {
            m.serialize_entry(&format!("k{i}"), &i)?;
        }
        m.serialize_entry(&format!("k{}", self.repeat), &0)?;
        m.end()
    }
}

#[test]
fn encode_duplicate_key_is_an_error() {
    let err = to_bytes(&TwiceStruct("a")).unwrap_err();
    assert!(err.to_string().contains("duplicate"), "{err}");
    #[cfg(feature = "unicode-normalization")]
    {
        let err = to_bytes(&TwiceStruct("e\u{301}")).unwrap_err();
        assert!(err.to_string().contains("duplicate"), "{err}");
    }
    // Both before and after the key index replaces the inline list.
    for (n, repeat) in [(1, 0), (5, 3), (16, 0), (16, 15), (17, 16), (100, 0), (100, 57)] {
        assert!(to_bytes(&TwiceMap { n, repeat }).is_err(), "n={n} repeat={repeat}");
    }
}

#[test]
fn encode_many_distinct_keys_is_fine() {
    let map: BTreeMap<String, i64> = (0..100).map(|i| (format!("k{i}"), i)).collect();
    let back: BTreeMap<String, i64> = from_bytes(&to_bytes(&map).unwrap()).unwrap();
    assert_eq!(back, map);
    // The same key in sibling and nested objects isn't a duplicate.
    let nested = BTreeMap::from([("a".to_string(), BTreeMap::from([("a".to_string(), 1i64)]))]);
    let pair = (nested.clone(), nested);
    assert!(to_bytes(&pair).is_ok());
}

// ── Maps as Key-Value Arrays, records as Objects (§5.11.1) ────────────────────

mod kvarray {
    use super::*;
    use snowed::{decode, encode, SnowedValue};
    use std::collections::{BTreeMap, HashMap};

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
    }

    fn string(s: &str) -> Vec<u8> {
        let mut out = vec![0x91u8];
        out.push(s.len() as u8); // varuint: one byte below 128
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn int(i: i64) -> Vec<u8> {
        let mut out = vec![0x04u8];
        out.extend_from_slice(&i.to_le_bytes());
        out
    }

    fn pair(key: &[u8], value: &[u8]) -> Vec<u8> {
        let mut out = vec![0x80, 0x01, b'k'];
        out.extend_from_slice(key);
        out.extend_from_slice(&[0x01, b'v']);
        out.extend_from_slice(value);
        out.push(0x00);
        out
    }

    fn kv(pairs: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0x41];
        for p in pairs {
            out.extend_from_slice(p);
        }
        out.push(0xFF);
        out
    }

    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) -> Vec<u8> {
        let bytes = to_bytes(v).unwrap();
        assert_eq!(&from_bytes::<T>(&bytes).unwrap(), v);
        bytes
    }

    #[test]
    fn int_keyed_map_matches_spec_example() {
        let m = BTreeMap::from([(1i64, "one".to_string()), (2, "two".to_string())]);
        let bytes = round_trip(&m);
        assert_eq!(
            bytes,
            hex("41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 91 03 6F 6E 65 00 \
                 80 01 6B 04 02 00 00 00 00 00 00 00 01 76 91 03 74 77 6F 00 FF")
        );
        // The dynamic decoder sees the same map.
        assert_eq!(
            decode(&bytes).unwrap(),
            SnowedValue::KeyValueArray(vec![
                (SnowedValue::Int64(1), SnowedValue::String("one".into())),
                (SnowedValue::Int64(2), SnowedValue::String("two".into())),
            ])
        );
    }

    #[test]
    fn string_keyed_map_is_a_kvarray() {
        let m = BTreeMap::from([("a".to_string(), 1i64)]);
        let bytes = round_trip(&m);
        assert_eq!(bytes, kv(&[pair(&string("a"), &int(1))]));
        let empty: BTreeMap<String, i64> = BTreeMap::new();
        assert_eq!(round_trip(&empty), [0x41, 0xFF]);
        let hm: HashMap<String, i64> = HashMap::from([("x".into(), 1), ("y".into(), 2)]);
        assert_eq!(round_trip(&hm)[0], 0x41);
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Hash)]
    enum Color {
        Red,
        Green,
    }

    #[test]
    fn enum_keyed_map() {
        let m = BTreeMap::from([(Color::Red, 1i64), (Color::Green, 2)]);
        let bytes = round_trip(&m);
        assert_eq!(bytes, kv(&[pair(&string("Red"), &int(1)), pair(&string("Green"), &int(2))]));
    }

    #[test]
    fn uuid_keyed_map() {
        let a = SnowedUuid([1; 16]);
        let b = SnowedUuid([2; 16]);
        let m = BTreeMap::from([(a, 1i64), (b, 2)]);
        let bytes = round_trip(&m);
        match decode(&bytes).unwrap() {
            SnowedValue::KeyValueArray(pairs) => {
                assert_eq!(pairs[0].0, SnowedValue::Uuid([1; 16]));
                assert_eq!(pairs[1].0, SnowedValue::Uuid([2; 16]));
            }
            other => panic!("expected KeyValueArray, got {other:?}"),
        }
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord, Clone)]
    struct Coord {
        x: i64,
        y: i64,
    }

    #[test]
    fn struct_and_tuple_keyed_maps() {
        let m = BTreeMap::from([(Coord { x: 1, y: 2 }, "a".to_string()), (Coord { x: 3, y: 4 }, "b".to_string())]);
        let bytes = round_trip(&m);
        match decode(&bytes).unwrap() {
            SnowedValue::KeyValueArray(pairs) => assert!(matches!(pairs[0].0, SnowedValue::Object(_))),
            other => panic!("expected KeyValueArray, got {other:?}"),
        }
        let t = BTreeMap::from([((1i64, "a".to_string()), true), ((1, "b".to_string()), false)]);
        round_trip(&t);
        // Nested maps.
        let n = BTreeMap::from([(1i64, BTreeMap::from([(2i64, 3i64)]))]);
        round_trip(&n);
    }

    #[test]
    fn records_stay_objects() {
        assert_eq!(to_bytes(&Coord { x: 1, y: 2 }).unwrap()[0], 0x80);
    }

    #[test]
    fn map_reads_object_form() {
        let obj = object_with_raw_keys(&[(b"a", 1), (b"b", 2)]);
        let m: BTreeMap<String, i64> = from_bytes(&obj).unwrap();
        assert_eq!(m, BTreeMap::from([("a".to_string(), 1), ("b".to_string(), 2)]));
        let m: BTreeMap<Color, i64> = from_bytes(&object_with_raw_keys(&[(b"Red", 1)])).unwrap();
        assert_eq!(m, BTreeMap::from([(Color::Red, 1)]));
        // An empty Object is an empty map of any key type.
        let m: BTreeMap<i64, i64> = from_bytes(&[0x80, 0x00]).unwrap();
        assert!(m.is_empty());
        let m: BTreeMap<Coord, i64> = from_bytes(&[0x80, 0x00]).unwrap();
        assert!(m.is_empty());
    }

    #[test]
    fn record_reads_string_keyed_kvarray() {
        let bytes = kv(&[pair(&string("y"), &int(2)), pair(&string("x"), &int(1))]);
        assert_eq!(from_bytes::<Coord>(&bytes).unwrap(), Coord { x: 1, y: 2 });
        // Unknown keys are skipped, as for an Object.
        let bytes = kv(&[pair(&string("x"), &int(1)), pair(&string("z"), &kv(&[])), pair(&string("y"), &int(2))]);
        assert_eq!(from_bytes::<Coord>(&bytes).unwrap(), Coord { x: 1, y: 2 });
        // A non-String key is an error.
        let bytes = kv(&[pair(&int(1), &int(1))]);
        assert!(from_bytes::<Coord>(&bytes).is_err());
        // Duplicate String keys are an error.
        let bytes = kv(&[pair(&string("x"), &int(1)), pair(&string("x"), &int(2)), pair(&string("y"), &int(2))]);
        assert!(from_bytes::<Coord>(&bytes).is_err());
    }

    #[cfg(feature = "unicode-normalization")]
    #[test]
    fn record_from_kvarray_normalizes_keys() {
        let bytes = kv(&[pair(&string(NFD_E_ACUTE), &int(7))]);
        assert_eq!(from_bytes::<NfcField>(&bytes).unwrap(), NfcField { e: 7 });
        // NFC and NFD forms of one key collide.
        let bytes = kv(&[pair(&string(NFC_E_ACUTE), &int(1)), pair(&string(NFD_E_ACUTE), &int(2))]);
        let err = from_bytes::<NfcField>(&bytes).unwrap_err();
        assert!(err.to_string().contains("NFC"), "{err}");
        // ...but are distinct keys to a map.
        let m: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn v_before_k() {
        let mut p = vec![0x80, 0x01, b'v'];
        p.extend_from_slice(&string("one"));
        p.extend_from_slice(&[0x01, b'k']);
        p.extend_from_slice(&int(1));
        p.push(0x00);
        let m: BTreeMap<i64, String> = from_bytes(&kv(&[p.clone(), pair(&int(2), &string("two"))])).unwrap();
        assert_eq!(m, BTreeMap::from([(1, "one".to_string()), (2, "two".to_string())]));
        // Record, too.
        let mut q = vec![0x80, 0x01, b'v'];
        q.extend_from_slice(&int(5));
        q.extend_from_slice(&[0x01, b'k']);
        q.extend_from_slice(&string("x"));
        q.push(0x00);
        assert_eq!(from_bytes::<Coord>(&kv(&[q, pair(&string("y"), &int(6))])).unwrap(), Coord { x: 5, y: 6 });
    }

    #[test]
    fn invalid_pairs() {
        type M = BTreeMap<i64, i64>;
        assert!(from_bytes::<M>(&kv(&[int(1)])).is_err()); // not an Object
        let mut no_v = vec![0x80, 0x01, b'k'];
        no_v.extend_from_slice(&int(1));
        no_v.push(0x00);
        assert!(from_bytes::<M>(&kv(&[no_v])).is_err());
        let mut no_k = vec![0x80, 0x01, b'v'];
        no_k.extend_from_slice(&int(1));
        no_k.push(0x00);
        assert!(from_bytes::<M>(&kv(&[no_k])).is_err());
        let mut extra = pair(&int(1), &int(2));
        extra.pop();
        extra.extend_from_slice(&[0x01, b'x', 0x00, 0x00]);
        assert!(from_bytes::<M>(&kv(&[extra])).is_err());
        assert!(from_bytes::<M>(&kv(&[vec![0x80, 0x00]])).is_err());
    }

    #[test]
    fn duplicate_keys_on_the_wire_are_errors() {
        let bytes = kv(&[pair(&int(1), &int(1)), pair(&int(1), &int(2))]);
        assert!(from_bytes::<BTreeMap<i64, i64>>(&bytes).is_err());
        let bytes = kv(&[pair(&string("a"), &int(1)), pair(&string("a"), &int(2))]);
        assert!(from_bytes::<HashMap<String, i64>>(&bytes).is_err());
        // Object keys compare by content, not field order.
        let a = hex("80 01 78 04 01 00 00 00 00 00 00 00 01 79 04 02 00 00 00 00 00 00 00 00");
        let b = hex("80 01 79 04 02 00 00 00 00 00 00 00 01 78 04 01 00 00 00 00 00 00 00 00");
        let bytes = kv(&[pair(&a, &int(1)), pair(&b, &int(2))]);
        assert!(from_bytes::<BTreeMap<Coord, i64>>(&bytes).is_err());
    }

    #[test]
    fn duplicate_keys_by_platform_equality_are_not_detected() {
        // Documented gap: Int64 1 and UInt64 1 are distinct Snowed keys, but
        // both are `1u64`. Serde gives the deserializer no view of the target
        // map, so the later value replaces the earlier one.
        let u1 = hex("05 01 00 00 00 00 00 00 00");
        let bytes = kv(&[pair(&int(1), &int(1)), pair(&u1, &int(2))]);
        assert!(decode(&bytes).is_ok());
        let m: BTreeMap<u64, i64> = from_bytes(&bytes).unwrap();
        assert_eq!(m, BTreeMap::from([(1, 2)]));
    }

    #[derive(Serialize)]
    struct CoordYX {
        y: i64,
        x: i64,
    }

    /// A map with two equal keys, as a buggy hand-written impl might write.
    struct DupKeys;
    impl Serialize for DupKeys {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeMap;
            let mut m = s.serialize_map(None)?;
            m.serialize_entry(&Coord { x: 1, y: 2 }, &1)?;
            // Same Object, fields written in another order.
            m.serialize_entry(&CoordYX { y: 2, x: 1 }, &2)?;
            m.end()
        }
    }

    #[test]
    fn encode_duplicate_structured_key_is_an_error() {
        assert!(to_bytes(&DupKeys).is_err());
        // Decimal keys compare canonically.
        struct DupDecimal;
        impl Serialize for DupDecimal {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let mut m = s.serialize_map(None)?;
                m.serialize_entry(&SnowedDecimal("1.50".into()), &1)?;
                m.serialize_entry(&SnowedDecimal("1.5".into()), &2)?;
                m.end()
            }
        }
        assert!(to_bytes(&DupDecimal).is_err());
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Flattened {
        id: i64,
        #[serde(flatten)]
        extra: BTreeMap<String, i64>,
    }

    #[test]
    fn flatten_is_written_as_kvarray() {
        let v = Flattened { id: 1, extra: BTreeMap::from([("a".to_string(), 2)]) };
        let bytes = round_trip(&v);
        assert_eq!(bytes[0], 0x41);
        assert_eq!(bytes, kv(&[pair(&string("id"), &int(1)), pair(&string("a"), &int(2))]));
        // An Object written by another implementation reads too.
        let obj = object_with_raw_keys(&[(b"id", 1), (b"a", 2)]);
        assert_eq!(from_bytes::<Flattened>(&obj).unwrap(), v);
    }

    #[test]
    fn serde_map_bytes_match_snowed_value_encode() {
        let m = BTreeMap::from([(1i64, true)]);
        let value = SnowedValue::KeyValueArray(vec![(SnowedValue::Int64(1), SnowedValue::Bool(true))]);
        assert_eq!(snowed::serde::to_bytes(&m).unwrap(), encode(&value).unwrap());
    }

    #[test]
    fn pairs_count_toward_depth() {
        use snowed::serde::{Deserializer, Serializer};
        // Map (1) → pair (2) → Vec value (3).
        let m = BTreeMap::from([(1i64, vec![1i64])]);
        let mut s = Serializer::with_max_depth(2);
        assert!(m.serialize(&mut s).is_err());
        let mut s = Serializer::with_max_depth(3);
        m.serialize(&mut s).unwrap();
        let bytes = s.into_bytes();
        let mut d = Deserializer::with_max_depth(&bytes, 2);
        assert!(BTreeMap::<i64, Vec<i64>>::deserialize(&mut d).is_err());
        let mut d = Deserializer::with_max_depth(&bytes, 3);
        assert_eq!(BTreeMap::<i64, Vec<i64>>::deserialize(&mut d).unwrap(), m);
        // v before k: the skipped value is depth-checked too.
        let mut p = vec![0x80, 0x01, b'v', 0x40];
        p.extend_from_slice(&int(1));
        p.extend_from_slice(&[0xFF, 0x01, b'k']);
        p.extend_from_slice(&int(1));
        p.push(0x00);
        let bytes = kv(&[p]);
        let mut d = Deserializer::with_max_depth(&bytes, 2);
        assert!(BTreeMap::<i64, Vec<i64>>::deserialize(&mut d).is_err());
        let mut d = Deserializer::with_max_depth(&bytes, 3);
        assert_eq!(BTreeMap::<i64, Vec<i64>>::deserialize(&mut d).unwrap(), m);
    }

    #[test]
    fn deserialize_any_reads_kvarray_as_map() {
        let bytes = kv(&[pair(&string("a"), &int(1))]);
        let v: serde_json::Value = from_bytes(&bytes).unwrap();
        assert_eq!(v, serde_json::json!({"a": 1}));
    }
}

// ── Spec 0.4: Binary-family forms, targets, Document Header ───────────────────

mod format_0_4 {
    use super::*;
    use snowed::serde::{to_bytes as to_bytes_default, Deserializer, Serializer};
    use snowed::{decode_prefix, EncodingTarget, SnowedValue, DEFAULT_MAX_DEPTH};
    use std::collections::BTreeMap;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
    }

    fn fixed(ty: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![ty];
        out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn var(ty: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![ty, payload.len() as u8];
        out.extend_from_slice(payload);
        out
    }

    fn with_header(doc: &[u8]) -> Vec<u8> {
        let mut out = hex("FE 01");
        out.extend_from_slice(doc);
        out
    }

    const U: [u8; 16] = [7; 16];

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Color {
        Red,
        Green,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    struct Typed {
        s: String,
        #[serde(with = "serde_bytes")]
        b: Vec<u8>,
        u: SnowedUuid,
        d: String,
        c: Color,
    }

    /// `Typed` as an Object whose Binary-family values all use `form`
    /// (`fixed` or `var`, with the matching base byte).
    fn typed_bytes(form: fn(u8, &[u8]) -> Vec<u8>, base: u8) -> Vec<u8> {
        let mut out = vec![0x80];
        for (k, v) in [
            ("s", form(base + 1, b"hi")),
            ("b", form(base, &[1, 2])),
            ("u", form(base + 3, &U)),
            ("d", form(base + 2, b"2.5")),
            ("c", form(base + 1, b"Red")),
        ] {
            out.push(1);
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(&v);
        }
        out.push(0x00);
        out
    }

    fn expected_typed() -> Typed {
        Typed { s: "hi".into(), b: vec![1, 2], u: SnowedUuid(U), d: "2.5".into(), c: Color::Red }
    }

    #[test]
    fn typed_decoding_reads_both_forms() {
        assert_eq!(from_bytes::<Typed>(&typed_bytes(fixed, 0x10)).unwrap(), expected_typed());
        assert_eq!(from_bytes::<Typed>(&typed_bytes(var, 0x90)).unwrap(), expected_typed());
        // Each special type, in each form.
        assert_eq!(from_bytes::<SnowedDecimal>(&fixed(0x12, b"1.5")).unwrap().0, "1.5");
        assert_eq!(from_bytes::<SnowedDecimal>(&var(0x92, b"1.5")).unwrap().0, "1.5");
        assert!(from_bytes::<SnowedDecimal>(&fixed(0x12, b"1e5")).is_err());
        assert_eq!(from_bytes::<SnowedUuid>(&fixed(0x13, &U)).unwrap(), SnowedUuid(U));
        assert_eq!(from_bytes::<SnowedUuid>(&var(0x93, &U)).unwrap(), SnowedUuid(U));
        assert_eq!(from_bytes::<String>(&fixed(0x11, b"x")).unwrap(), "x");
        assert_eq!(from_bytes::<serde_bytes::ByteBuf>(&fixed(0x10, b"x")).unwrap().as_slice(), b"x");
        assert_eq!(from_bytes::<serde_bytes::ByteBuf>(&var(0x94, b"x")).unwrap().as_slice(), b"x");
        assert_eq!(from_bytes::<Color>(&fixed(0x11, b"Green")).unwrap(), Color::Green);
        // UUIDs must be exactly 16 bytes in either form.
        assert!(from_bytes::<SnowedUuid>(&fixed(0x13, &[0; 15])).is_err());
        assert!(from_bytes::<SnowedUuid>(&var(0x93, &[0; 17])).is_err());
    }

    #[test]
    fn typed_decoding_reads_mixed_forms() {
        let doc = hex("40 11 01 00 00 00 00 00 00 00 61 91 01 62 FF");
        assert_eq!(from_bytes::<Vec<String>>(&doc).unwrap(), ["a", "b"]);
        // A record read from a String-keyed Key-Value Array, keys in both forms.
        #[derive(Debug, PartialEq, Deserialize)]
        struct R {
            a: i64,
            b: i64,
        }
        let mut kv = vec![0x41];
        for (key, n) in [(fixed(0x11, b"a"), 1u8), (var(0x91, b"b"), 2)] {
            kv.extend_from_slice(&[0x80, 0x01, b'k']);
            kv.extend_from_slice(&key);
            kv.extend_from_slice(&[0x01, b'v', 0x04, n, 0, 0, 0, 0, 0, 0, 0, 0x00]);
        }
        kv.push(0xFF);
        assert_eq!(from_bytes::<R>(&kv).unwrap(), R { a: 1, b: 2 });
        // A map with the same String key in both forms has a duplicate key.
        let mut dup = vec![0x41];
        for key in [fixed(0x11, b"a"), var(0x91, b"a")] {
            dup.extend_from_slice(&[0x80, 0x01, b'k']);
            dup.extend_from_slice(&key);
            dup.extend_from_slice(&[0x01, b'v', 0x00, 0x00]);
        }
        dup.push(0xFF);
        assert!(from_bytes::<BTreeMap<String, ()>>(&dup).is_err());
    }

    #[test]
    fn deserialize_any_reads_both_forms() {
        let doc = hex("40 11 01 00 00 00 00 00 00 00 61 91 01 62 FF");
        let v: serde_json::Value = from_bytes(&doc).unwrap();
        assert_eq!(v, serde_json::json!(["a", "b"]));
    }

    // ── Encoding ─────────────────────────────────────────────────────────────

    #[derive(Serialize)]
    struct All {
        s: &'static str,
        #[serde(with = "serde_bytes")]
        b: Vec<u8>,
        u: SnowedUuid,
        d: SnowedDecimal,
        t: SnowedDateTime,
        m: BTreeMap<String, SnowedUuid>,
    }

    fn all() -> All {
        All {
            s: "hi",
            b: vec![1],
            u: SnowedUuid(U),
            d: SnowedDecimal("1.50".into()),
            t: SnowedDateTime(0.0),
            m: BTreeMap::from([("k".to_string(), SnowedUuid(U))]),
        }
    }

    fn all_bytes(form: fn(u8, &[u8]) -> Vec<u8>, base: u8) -> Vec<u8> {
        let mut out = vec![0x80];
        let mut field = |k: u8, v: &[u8]| {
            out.extend_from_slice(&[0x01, k]);
            out.extend_from_slice(v);
        };
        field(b's', &form(base + 1, b"hi"));
        field(b'b', &form(base, &[1]));
        field(b'u', &form(base + 3, &U));
        field(b'd', &form(base + 2, b"1.5"));
        field(b't', &hex("09 00 00 00 00 00 00 00 00"));
        let mut m = vec![0x41, 0x80, 0x01, b'k'];
        m.extend(form(base + 1, b"k"));
        m.extend_from_slice(&[0x01, b'v']);
        m.extend(form(base + 3, &U));
        m.extend_from_slice(&[0x00, 0xFF]);
        field(b'm', &m);
        out.push(0x00);
        out
    }

    #[test]
    fn default_output_has_header_and_varuint_forms() {
        assert_eq!(to_bytes_default(&all()).unwrap(), with_header(&all_bytes(var, 0x90)));
        assert_eq!(to_bytes_default("hi").unwrap(), hex("FE 01 91 02 68 69"));
        assert_eq!(to_bytes_default(&SnowedUuid(U)).unwrap(), with_header(&var(0x93, &U)));
        assert_eq!(to_bytes_default(&SnowedDateTime(0.0)).unwrap(), hex("FE 01 09 00 00 00 00 00 00 00 00"));
        assert_eq!(to_bytes_default(&None::<u8>).unwrap(), hex("FE 01 00"));
        assert_eq!(to_bytes_default(&Some(true)).unwrap(), hex("FE 01 03"));
    }

    #[test]
    fn header_suppressed() {
        let bare = EncodeOptions::new().write_header(false);
        assert_eq!(to_bytes_with_options(&all(), &bare).unwrap(), all_bytes(var, 0x90));
        assert_eq!(to_bytes_with_options(&SnowedUuid(U), &bare).unwrap(), var(0x93, &U));
    }

    #[test]
    fn target_0_3_output() {
        let legacy = EncodeOptions::new().target(EncodingTarget::V0_3);
        assert_eq!(to_bytes_with_options(&all(), &legacy).unwrap(), all_bytes(fixed, 0x10));
        assert_eq!(to_bytes_with_options(&all(), &legacy.write_header(true)).unwrap(), all_bytes(fixed, 0x10));
        assert_eq!(to_bytes_with_options(&SnowedUuid(U), &legacy).unwrap(), fixed(0x13, &U));
        assert_eq!(to_bytes_with_options(&SnowedDecimal("-0.0".into()), &legacy).unwrap(), fixed(0x12, b"0"));
        // And it reads back.
        let bytes = to_bytes_with_options(&all(), &legacy).unwrap();
        let v = snowed::decode(&bytes).unwrap();
        let SnowedValue::Object(o) = v else { panic!() };
        assert_eq!(o["u"], SnowedValue::Uuid(U));
    }

    #[test]
    fn special_types_write_one_header() {
        // A UUID/Decimal/DateTime at the root, nested, and as a map key or
        // value is serialized through a separate buffer; none adds a header.
        let nested = vec![(SnowedUuid(U), SnowedDecimal("1".into()))];
        let bytes = to_bytes_default(&nested).unwrap();
        assert_eq!(&bytes[..2], &[0xFE, 0x01]);
        assert!(!bytes[2..].windows(2).any(|w| w == [0xFE, 0x01]), "{bytes:02X?}");
        let map = BTreeMap::from([(SnowedUuid(U), vec![SnowedUuid(U)])]);
        let bytes = to_bytes_default(&map).unwrap();
        let bare = to_bytes_with_options(&map, &EncodeOptions::new().write_header(false)).unwrap();
        assert_eq!(bytes, with_header(&bare));
        assert!(snowed::decode(&bytes).is_ok());
    }

    #[test]
    fn serializer_writes_a_header_per_root_value() {
        let mut ser = Serializer::new();
        1u8.serialize(&mut ser).unwrap();
        "two".serialize(&mut ser).unwrap();
        vec![SnowedUuid(U)].serialize(&mut ser).unwrap();
        let stream = ser.into_bytes();
        let mut expected = hex("FE 01 05 01 00 00 00 00 00 00 00 FE 01 91 03 74 77 6F FE 01 40");
        expected.extend(var(0x93, &U));
        expected.push(0xFF);
        assert_eq!(stream, expected);

        // Read back value by value, each with its header.
        let mut de = Deserializer::new(&stream);
        assert_eq!(u8::deserialize(&mut de).unwrap(), 1);
        assert_eq!(de.header_revision(), Some(1));
        let mut de = Deserializer::new(de.remaining());
        assert_eq!(String::deserialize(&mut de).unwrap(), "two");
        let mut de = Deserializer::new(de.remaining());
        assert_eq!(Vec::<SnowedUuid>::deserialize(&mut de).unwrap(), [SnowedUuid(U)]);
        assert!(de.remaining().is_empty());

        // The value-level reader sees the same stream.
        let (first, used) = decode_prefix(&stream, DEFAULT_MAX_DEPTH).unwrap();
        assert_eq!((first.revision, first.value), (Some(1), SnowedValue::UInt64(1)));
        assert_eq!(used, 11);
    }

    #[test]
    fn serializer_with_options() {
        let mut ser = Serializer::with_options(EncodeOptions::new().target(EncodingTarget::V0_3));
        "a".serialize(&mut ser).unwrap();
        "b".serialize(&mut ser).unwrap();
        let mut expected = fixed(0x11, b"a");
        expected.extend(fixed(0x11, b"b"));
        assert_eq!(ser.into_bytes(), expected);
    }

    // ── Decoding the header ───────────────────────────────────────────────────

    #[test]
    fn header_revisions_are_accepted() {
        for (rev, h) in [(0u64, "FE 00"), (1, "FE 01"), (2, "FE 02"), (128, "FE 80 01")] {
            let mut doc = hex(h);
            doc.extend(var(0x91, b"hi"));
            assert_eq!(from_bytes::<String>(&doc).unwrap(), "hi", "{h}");
            let mut de = Deserializer::new(&doc);
            assert_eq!(de.header_revision(), None);
            assert_eq!(String::deserialize(&mut de).unwrap(), "hi");
            assert_eq!(de.header_revision(), Some(rev));
        }
        let mut de = Deserializer::new(&[0x03]);
        assert!(bool::deserialize(&mut de).unwrap());
        assert_eq!(de.header_revision(), None);
    }

    #[test]
    fn header_before_every_kind_of_root() {
        assert_eq!(from_bytes::<Option<u8>>(&hex("FE 01 00")).unwrap(), None);
        assert_eq!(from_bytes::<Option<u8>>(&hex("FE 01 05 07 00 00 00 00 00 00 00")).unwrap(), Some(7));
        assert_eq!(from_bytes::<()>(&hex("FE 01 00")).unwrap(), ());
        assert!(from_bytes::<bool>(&hex("FE 01 03")).unwrap());
        assert_eq!(from_bytes::<Color>(&with_header(&var(0x91, b"Red"))).unwrap(), Color::Red);
        assert_eq!(from_bytes::<SnowedUuid>(&with_header(&var(0x93, &U))).unwrap(), SnowedUuid(U));
        assert_eq!(from_bytes::<Typed>(&with_header(&typed_bytes(var, 0x90))).unwrap(), expected_typed());
        assert!(from_bytes::<serde::de::IgnoredAny>(&hex("FE 01 40 FF")).is_ok());
        let v: serde_json::Value = from_bytes(&hex("FE 01 91 01 61")).unwrap();
        assert_eq!(v, serde_json::json!("a"));
    }

    #[test]
    fn header_errors() {
        // A second header, nested headers, a header with no value, bad revisions.
        assert!(from_bytes::<u8>(&hex("FE 01 FE 01 05 01 00 00 00 00 00 00 00")).is_err());
        assert!(from_bytes::<Option<u8>>(&hex("FE 01 FE 01 00")).is_err());
        assert!(from_bytes::<serde_json::Value>(&hex("FE 01 FE 01 00")).is_err());
        assert!(from_bytes::<Vec<u8>>(&hex("40 FE 01 FF")).is_err());
        assert!(from_bytes::<Vec<serde_json::Value>>(&hex("FE 01 40 FE 01 00 FF")).is_err());
        assert!(from_bytes::<serde_json::Value>(&hex("80 01 61 FE 01 00 00")).is_err());
        assert!(from_bytes::<BTreeMap<String, ()>>(&hex("41 80 01 6B FE 01 91 00 01 76 00 00 FF")).is_err());
        assert!(from_bytes::<()>(&hex("FE 01")).is_err());
        assert!(from_bytes::<()>(&hex("FE 80 00 00")).is_err());
        assert!(from_bytes::<()>(&hex("FE 80")).is_err());
        assert!(from_bytes::<()>(&hex("FE 01 00 00")).is_err()); // trailing bytes
    }

    // ── Reserved and Vector element type bytes (§4.5) ────────────────────────

    #[test]
    fn reserved_bytes_are_rejected() {
        #[derive(Debug, Deserialize)]
        struct Known {
            #[allow(dead_code)]
            a: Option<i64>,
        }
        for b in [0xB0u8, 0xC0, 0xDF, 0xE0, 0xEF, 0xF0, 0xFD] {
            let payload = [b, 0, 0, 0, 0, 0, 0, 0, 0];
            // At the root, for every kind of target type.
            assert!(from_bytes::<serde_json::Value>(&payload).is_err(), "0x{b:02X}");
            assert!(from_bytes::<Known>(&payload).is_err(), "0x{b:02X}");
            assert!(from_bytes::<BTreeMap<String, i64>>(&payload).is_err(), "0x{b:02X}");
            assert!(from_bytes::<serde::de::IgnoredAny>(&payload).is_err(), "0x{b:02X}");
            assert!(from_bytes::<Option<i64>>(&payload).is_err(), "0x{b:02X}");
            assert!(from_bytes::<serde_bytes::ByteBuf>(&payload).is_err(), "0x{b:02X}");
            // As an array element and as a known field's value.
            let mut arr = vec![0x40];
            arr.extend_from_slice(&payload);
            arr.push(0xFF);
            assert!(from_bytes::<Vec<serde_json::Value>>(&arr).is_err(), "0x{b:02X}");
            let mut known = vec![0x80, 0x01, b'a'];
            known.extend_from_slice(&payload);
            known.push(0x00);
            assert!(from_bytes::<Known>(&known).is_err(), "0x{b:02X}");
            // In an unknown field being skipped, directly and nested.
            let mut unknown = vec![0x80, 0x01, b'z'];
            unknown.extend_from_slice(&payload);
            unknown.push(0x00);
            assert!(from_bytes::<Known>(&unknown).is_err(), "0x{b:02X}");
            let mut deep = vec![0x80, 0x01, b'z', 0x40, 0x80, 0x01, b'q'];
            deep.extend_from_slice(&payload);
            deep.extend_from_slice(&[0x00, 0xFF, 0x00]);
            assert!(from_bytes::<Known>(&deep).is_err(), "0x{b:02X}");
        }
        // 0xFE in a skipped field is an error too.
        assert!(from_bytes::<Known>(&hex("80 01 7A FE 01 00 00")).is_err());
    }

    #[test]
    fn skipping_unknown_fields_handles_every_form() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Known {
            a: i64,
        }
        let mut doc = vec![0x80];
        let mut field = |k: u8, v: &[u8]| {
            doc.extend_from_slice(&[0x01, k]);
            doc.extend_from_slice(v);
        };
        field(b'b', &[0x03]); // Bool: no payload
        field(b'c', &[0x02]);
        field(b'f', &fixed(0x10, b"xyz"));
        field(b'g', &fixed(0x13, &U));
        field(b'h', &var(0x91, b"xyz"));
        field(b'i', &var(0x94, b"vec"));
        field(b'j', &fixed(0x3F, b""));
        field(b'k', &hex("81 01 6E 90 00 00")); // Object subtype 0x81
        field(b'a', &hex("04 2A 00 00 00 00 00 00 00"));
        doc.push(0x00);
        assert_eq!(from_bytes::<Known>(&doc).unwrap(), Known { a: 42 });
        // A skipped UUID of the wrong length is still an error.
        assert!(from_bytes::<Known>(&[&[0x80, 0x01, b'u'][..], &fixed(0x13, &[0; 3]), &[0x00]].concat()).is_err());
    }

    #[test]
    fn high_key_lengths_still_decode() {
        for len in [0x90usize, 0xC0, 0xFE] {
            let key = "k".repeat(len);
            let mut doc = vec![0x80, len as u8];
            doc.extend_from_slice(key.as_bytes());
            doc.extend_from_slice(&[0x03, 0x00]);
            let m: BTreeMap<String, bool> = from_bytes(&doc).unwrap();
            assert_eq!(m, BTreeMap::from([(key, true)]), "length {len}");
        }
    }
}
