//! Serde round-trip tests for the Snowed serde feature.
//!
//! Run with: cargo test --features serde

#![allow(clippy::approx_constant)] // 3.14 is a wire-format test value, not an approximation of PI

use serde::{Deserialize, Serialize};
use snowed::serde::{from_bytes, to_bytes, DATETIME_TOKEN, DECIMAL_TOKEN, UUID_TOKEN};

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
    assert_eq!(bytes[0], 0x11);
    let v: String = from_bytes(&bytes).unwrap();
    assert_eq!(v, "hello");
}

#[test]
fn bytes_roundtrip() {
    let input: &[u8] = &[0xDE, 0xAD, 0xBE, 0xEF];
    let bytes = to_bytes(serde_bytes::Bytes::new(input)).unwrap();
    assert_eq!(bytes[0], 0x10);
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
        assert_eq!(bytes[0], 0x11); // String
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
    assert_eq!(bytes[0], 0x12); // Decimal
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
    assert_eq!(bytes[0], 0x13); // UUID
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
    assert_eq!(bytes[0], 0x11); // String
    let v: char = from_bytes(&bytes).unwrap();
    assert_eq!(v, 'Z');
}

#[test]
fn char_unicode_roundtrip() {
    let bytes = to_bytes(&'🌨').unwrap();
    assert_eq!(bytes[0], 0x11);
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
        let mut bytes = vec![0x12u8];
        bytes.push(payload.len() as u8); // varuint: one byte below 128
        bytes.extend_from_slice(payload.as_bytes());
        assert!(from_bytes::<SnowedDecimal>(&bytes).is_err(), "payload {payload:?}");
    }
}

#[test]
fn error_length_near_int32_max() {
    // varuint 0x7FFFFFFF, far more than the input holds.
    let bytes = [0x10u8, 0xFF, 0xFF, 0xFF, 0xFF, 0x07];
    assert!(from_bytes::<serde_bytes::ByteBuf>(&bytes).is_err());
}

#[test]
fn varuint_lengths() {
    // Minimal varuint lengths on encode (§3.3).
    assert_eq!(to_bytes(&"hello").unwrap(), [0x11, 0x05, b'h', b'e', b'l', b'l', b'o']);
    let long = "x".repeat(200);
    let bytes = to_bytes(&long).unwrap();
    assert_eq!(&bytes[..3], &[0x11, 0xC8, 0x01]);
    assert_eq!(from_bytes::<String>(&bytes).unwrap(), long);
    let blob = serde_bytes::ByteBuf::from(vec![1u8; 16_384]);
    let bytes = to_bytes(&blob).unwrap();
    assert_eq!(&bytes[..4], &[0x10, 0x80, 0x80, 0x01]);
    assert_eq!(from_bytes::<serde_bytes::ByteBuf>(&bytes).unwrap(), blob);
}

#[test]
fn error_bad_varuint_lengths() {
    // Non-minimal.
    assert!(from_bytes::<String>(&[0x11, 0x81, 0x00, b'a']).is_err());
    assert!(from_bytes::<String>(&[0x11, 0x80, 0x00]).is_err());
    assert!(from_bytes::<serde_bytes::ByteBuf>(&[0x10, 0x80, 0x00]).is_err());
    // Overflow.
    let mut bytes = vec![0x10u8];
    bytes.extend_from_slice(&[0xFF; 9]);
    bytes.push(0x02);
    assert!(from_bytes::<serde_bytes::ByteBuf>(&bytes).is_err());
    // Truncated.
    assert!(from_bytes::<String>(&[0x11, 0x80]).is_err());
    // Skipped values are checked too.
    #[derive(Debug, Deserialize)]
    struct Empty {}
    assert!(from_bytes::<Empty>(&[0x80, 0x01, b'x', 0x10, 0x80, 0x00, 0x00]).is_err());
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

// ── Reserved type bytes 0x90–0xFE (§4.5) ─────────────────────────────────────

#[test]
fn reserved_type_is_rejected_by_typed_decoder() {
    use std::collections::BTreeMap;
    for b in [0x90u8, 0xC0, 0xFE] {
        // At the root, whatever the target type.
        assert!(from_bytes::<i64>(&[b, 0x00]).is_err());
        assert!(from_bytes::<Partial>(&[b, 0x00]).is_err());
        assert!(from_bytes::<BTreeMap<String, i64>>(&[b, 0x00]).is_err());
        assert!(from_bytes::<Option<i64>>(&[b, 0x00]).is_err());
        // Inside an Array.
        assert!(from_bytes::<Vec<i64>>(&[0x40, b, 0x00, 0xFF]).is_err());
        // As a known field's value.
        let mut bytes = vec![0x80u8, 0x01, b'x', b, 0x00];
        bytes.extend_from_slice(&[0x01, b'y', 0x04]);
        bytes.extend_from_slice(&2i64.to_le_bytes());
        bytes.push(0x00);
        assert!(from_bytes::<Partial>(&bytes).is_err());
    }
}

#[test]
fn reserved_type_in_skipped_field_is_rejected() {
    // {"x": 1, "y": 2, "extra": <0xC0 0x00>}: "extra" is unknown to Partial
    // and skipped, but the reserved byte isn't rounded down to an Object.
    for b in [0x90u8, 0xC0, 0xFE] {
        let mut bytes = vec![0x80u8, 0x01, b'x', 0x04];
        bytes.extend_from_slice(&1i64.to_le_bytes());
        bytes.extend_from_slice(&[0x01, b'y', 0x04]);
        bytes.extend_from_slice(&2i64.to_le_bytes());
        bytes.push(5);
        bytes.extend_from_slice(b"extra");
        bytes.extend_from_slice(&[b, 0x00]);
        bytes.push(0x00);
        let err = from_bytes::<Partial>(&bytes).unwrap_err();
        assert!(err.to_string().contains("reserved"), "{err}");
    }
}

#[test]
fn reserved_range_key_length_in_typed_decoder() {
    // A 192-byte (0xC0) key decodes, as a map key and as a skipped field.
    use std::collections::BTreeMap;
    let key = "k".repeat(0xC0);
    let mut bytes = vec![0x80u8, 0xC0];
    bytes.extend_from_slice(key.as_bytes());
    bytes.push(0x04);
    bytes.extend_from_slice(&7i64.to_le_bytes());
    bytes.push(0x00);
    let map: BTreeMap<String, i64> = from_bytes(&bytes).unwrap();
    assert_eq!(map, BTreeMap::from([(key.clone(), 7)]));

    #[derive(Debug, PartialEq, Deserialize)]
    struct Empty {}
    assert_eq!(from_bytes::<Empty>(&bytes).unwrap(), Empty {});
}

// ── Interop: serde output matches SnowedValue encode output ───────────────────

#[test]
fn serde_bytes_match_snowed_value_encode() {
    use snowed::{encode, SnowedValue};
    use std::collections::BTreeMap;

    let p = Point { x: 7, y: -3 };
    let serde_bytes = to_bytes(&p).unwrap();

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
        let mut out = vec![0x11u8];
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
            hex("41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 11 03 6F 6E 65 00 \
                 80 01 6B 04 02 00 00 00 00 00 00 00 01 76 11 03 74 77 6F 00 FF")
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
        assert_eq!(to_bytes(&m).unwrap(), encode(&value).unwrap());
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
