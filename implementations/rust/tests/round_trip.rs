#![allow(clippy::approx_constant)] // 3.14 is a wire-format test value, not an approximation of PI

extern crate alloc;

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use snowed::{
    decode, decode_with_max_depth, encode, encode_with_max_depth, DecodeError, EncodeError, SnowedValue,
};

// ────────────────────────────────────────────────────────────────────────────
// Helpers
// ────────────────────────────────────────────────────────────────────────────

fn round_trip(value: &SnowedValue) -> SnowedValue {
    let encoded = encode(value).expect("encode failed");
    decode(&encoded).expect("round-trip decode failed")
}

fn assert_bytes(value: &SnowedValue, expected_hex: &str) {
    let encoded = encode(value).expect("encode failed");
    let expected: Vec<u8> = expected_hex
        .split_whitespace()
        .map(|h| u8::from_str_radix(h, 16).unwrap())
        .collect();
    assert_eq!(
        encoded, expected,
        "encoded bytes mismatch for {:?}",
        value
    );
}

// ────────────────────────────────────────────────────────────────────────────
// Round-trip tests
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn null_round_trip() {
    assert_eq!(round_trip(&SnowedValue::Null), SnowedValue::Null);
}

#[test]
fn bool_false_round_trip() {
    assert_eq!(round_trip(&SnowedValue::Bool(false)), SnowedValue::Bool(false));
}

#[test]
fn bool_true_round_trip() {
    assert_eq!(round_trip(&SnowedValue::Bool(true)), SnowedValue::Bool(true));
}

#[test]
fn int64_zero() {
    assert_eq!(round_trip(&SnowedValue::Int64(0)), SnowedValue::Int64(0));
}

#[test]
fn int64_positive() {
    assert_eq!(round_trip(&SnowedValue::Int64(42)), SnowedValue::Int64(42));
}

#[test]
fn int64_negative() {
    assert_eq!(round_trip(&SnowedValue::Int64(-1)), SnowedValue::Int64(-1));
}

#[test]
fn int64_min() {
    assert_eq!(round_trip(&SnowedValue::Int64(i64::MIN)), SnowedValue::Int64(i64::MIN));
}

#[test]
fn int64_max() {
    assert_eq!(round_trip(&SnowedValue::Int64(i64::MAX)), SnowedValue::Int64(i64::MAX));
}

#[test]
fn uint64_zero() {
    assert_eq!(round_trip(&SnowedValue::UInt64(0)), SnowedValue::UInt64(0));
}

#[test]
fn uint64_max() {
    assert_eq!(round_trip(&SnowedValue::UInt64(u64::MAX)), SnowedValue::UInt64(u64::MAX));
}

#[test]
fn uint64_above_i64_max() {
    let v = i64::MAX as u64 + 1;
    assert_eq!(round_trip(&SnowedValue::UInt64(v)), SnowedValue::UInt64(v));
}

#[test]
fn float64_pi() {
    assert_eq!(round_trip(&SnowedValue::Float64(3.14)), SnowedValue::Float64(3.14));
}

#[test]
fn float64_negative_zero() {
    let rt = round_trip(&SnowedValue::Float64(-0.0_f64));
    match rt {
        SnowedValue::Float64(v) => assert!(v.is_sign_negative(), "expected -0.0"),
        _ => panic!("expected Float64"),
    }
}

#[test]
fn float64_infinity() {
    assert_eq!(round_trip(&SnowedValue::Float64(f64::INFINITY)), SnowedValue::Float64(f64::INFINITY));
    assert_eq!(round_trip(&SnowedValue::Float64(f64::NEG_INFINITY)), SnowedValue::Float64(f64::NEG_INFINITY));
}

#[test]
fn float64_nan() {
    let rt = round_trip(&SnowedValue::Float64(f64::NAN));
    match rt {
        SnowedValue::Float64(v) => assert!(v.is_nan()),
        _ => panic!("expected Float64"),
    }
}

#[test]
fn datetime_epoch() {
    assert_eq!(round_trip(&SnowedValue::DateTime(0.0)), SnowedValue::DateTime(0.0));
}

#[test]
fn datetime_positive() {
    let ms = 1_700_000_000_000.0_f64;
    assert_eq!(round_trip(&SnowedValue::DateTime(ms)), SnowedValue::DateTime(ms));
}

#[test]
fn datetime_negative() {
    let ms = -1_000_000.0_f64;
    assert_eq!(round_trip(&SnowedValue::DateTime(ms)), SnowedValue::DateTime(ms));
}

#[test]
fn binary_empty() {
    assert_eq!(round_trip(&SnowedValue::Binary(vec![])), SnowedValue::Binary(vec![]));
}

#[test]
fn binary_payload() {
    let bytes = vec![0xDE, 0xAD, 0xBE, 0xEF];
    assert_eq!(round_trip(&SnowedValue::Binary(bytes.clone())), SnowedValue::Binary(bytes));
}

#[test]
fn string_empty() {
    assert_eq!(
        round_trip(&SnowedValue::String(String::new())),
        SnowedValue::String(String::new())
    );
}

#[test]
fn string_hello() {
    let s = "hello".to_string();
    assert_eq!(round_trip(&SnowedValue::String(s.clone())), SnowedValue::String(s));
}

#[test]
fn string_unicode() {
    let s = "こんにちは🌨️".to_string();
    assert_eq!(round_trip(&SnowedValue::String(s.clone())), SnowedValue::String(s));
}

#[test]
fn decimal_integer() {
    let d = SnowedValue::Decimal("42".to_string());
    assert_eq!(round_trip(&d), d);
}

#[test]
fn decimal_fractional() {
    let d = SnowedValue::Decimal("3.14159".to_string());
    assert_eq!(round_trip(&d), d);
}

#[test]
fn decimal_negative() {
    let d = SnowedValue::Decimal("-0.001".to_string());
    assert_eq!(round_trip(&d), d);
}

#[test]
fn decimal_zero() {
    let d = SnowedValue::Decimal("0".to_string());
    assert_eq!(round_trip(&d), d);
}

#[test]
fn uuid_round_trip() {
    // 550e8400-e29b-41d4-a716-446655440000
    let bytes: [u8; 16] = [
        0x55, 0x0e, 0x84, 0x00,
        0xe2, 0x9b,
        0x41, 0xd4,
        0xa7, 0x16,
        0x44, 0x66, 0x55, 0x44, 0x00, 0x00,
    ];
    assert_eq!(round_trip(&SnowedValue::Uuid(bytes)), SnowedValue::Uuid(bytes));
}

#[test]
fn array_empty() {
    assert_eq!(round_trip(&SnowedValue::Array(vec![])), SnowedValue::Array(vec![]));
}

#[test]
fn array_mixed() {
    let arr = SnowedValue::Array(vec![
        SnowedValue::Bool(true),
        SnowedValue::Int64(42),
        SnowedValue::String("hi".to_string()),
    ]);
    assert_eq!(round_trip(&arr), arr);
}

#[test]
fn array_nested() {
    let inner = SnowedValue::Array(vec![SnowedValue::Int64(1), SnowedValue::Int64(2)]);
    let outer = SnowedValue::Array(vec![inner, SnowedValue::Null]);
    assert_eq!(round_trip(&outer), outer);
}

#[test]
fn object_empty() {
    assert_eq!(
        round_trip(&SnowedValue::Object(BTreeMap::new())),
        SnowedValue::Object(BTreeMap::new())
    );
}

#[test]
fn object_single_key() {
    let mut map = BTreeMap::new();
    map.insert("x".to_string(), SnowedValue::Int64(1));
    let obj = SnowedValue::Object(map);
    assert_eq!(round_trip(&obj), obj);
}

#[test]
fn object_nested() {
    let mut inner = BTreeMap::new();
    inner.insert("a".to_string(), SnowedValue::Bool(true));
    let mut outer = BTreeMap::new();
    outer.insert("inner".to_string(), SnowedValue::Object(inner));
    outer.insert("n".to_string(), SnowedValue::Null);
    let obj = SnowedValue::Object(outer);
    assert_eq!(round_trip(&obj), obj);
}

// ────────────────────────────────────────────────────────────────────────────
// Wire-byte tests (spec §5 examples)
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn wire_null() {
    assert_bytes(&SnowedValue::Null, "00");
}

#[test]
fn wire_bool_false() {
    assert_bytes(&SnowedValue::Bool(false), "02");
}

#[test]
fn wire_bool_true() {
    assert_bytes(&SnowedValue::Bool(true), "03");
}

#[test]
fn wire_int64_42() {
    assert_bytes(&SnowedValue::Int64(42), "04 2A 00 00 00 00 00 00 00");
}

#[test]
fn wire_int64_minus1() {
    assert_bytes(&SnowedValue::Int64(-1), "04 FF FF FF FF FF FF FF FF");
}

#[test]
fn wire_uint64_max() {
    assert_bytes(&SnowedValue::UInt64(u64::MAX), "05 FF FF FF FF FF FF FF FF");
}

#[test]
fn wire_float64_314() {
    // 3.14 in IEEE 754 LE
    assert_bytes(&SnowedValue::Float64(3.14), "08 1F 85 EB 51 B8 1E 09 40");
}

#[test]
fn wire_binary_deadbeef() {
    assert_bytes(
        &SnowedValue::Binary(vec![0xDE, 0xAD, 0xBE, 0xEF]),
        "10 04 DE AD BE EF",
    );
}

#[test]
fn wire_string_hello() {
    assert_bytes(
        &SnowedValue::String("hello".to_string()),
        "11 05 68 65 6C 6C 6F",
    );
}

#[test]
fn wire_uuid() {
    // 550e8400-e29b-41d4-a716-446655440000
    let bytes: [u8; 16] = [
        0x55, 0x0e, 0x84, 0x00,
        0xe2, 0x9b,
        0x41, 0xd4,
        0xa7, 0x16,
        0x44, 0x66, 0x55, 0x44, 0x00, 0x00,
    ];
    assert_bytes(
        &SnowedValue::Uuid(bytes),
        "13 10 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00",
    );
}

#[test]
fn wire_empty_array() {
    assert_bytes(&SnowedValue::Array(vec![]), "40 FF");
}

#[test]
fn wire_array_true_42() {
    assert_bytes(
        &SnowedValue::Array(vec![SnowedValue::Bool(true), SnowedValue::Int64(42)]),
        "40 03 04 2A 00 00 00 00 00 00 00 FF",
    );
}

#[test]
fn wire_empty_object() {
    assert_bytes(&SnowedValue::Object(BTreeMap::new()), "80 00");
}

#[test]
fn wire_object_x_1() {
    let mut map = BTreeMap::new();
    map.insert("x".to_string(), SnowedValue::Int64(1));
    assert_bytes(
        &SnowedValue::Object(map),
        "80 01 78 04 01 00 00 00 00 00 00 00 00",
    );
}

// ────────────────────────────────────────────────────────────────────────────
// Forward-compatibility tests (§4.4)
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn forward_compat_unknown_null_subtype_0x01() {
    // 0x01 → Null family → decode as Null
    let bytes = [0x01u8];
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Null);
}

#[test]
fn forward_compat_unknown_int_subtype_0x06() {
    // 0x06 → Int family → decode as Int64
    let mut bytes = vec![0x06u8];
    bytes.extend_from_slice(&42i64.to_le_bytes());
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Int64(42));
}

#[test]
fn forward_compat_unknown_float_subtype_0x0a() {
    // 0x0A → Float family → decode as Float64
    let mut bytes = vec![0x0Au8];
    bytes.extend_from_slice(&3.14f64.to_bits().to_le_bytes());
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Float64(3.14));
}

#[test]
fn forward_compat_unknown_binary_subtype_0x14() {
    // 0x14 → Binary family → decode as Binary
    let payload = b"test";
    let mut bytes = vec![0x14u8];
    bytes.push(payload.len() as u8); // varuint: one byte below 128
    bytes.extend_from_slice(payload);
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Binary(payload.to_vec()));
}

#[test]
fn forward_compat_unknown_array_subtype_0x42() {
    // 0x42 (0x41 is the Key-Value Array) → Array family → decode as Array
    let bytes = [0x42u8, 0x03u8, 0xFFu8]; // array [true] with unknown array type byte
    let result = decode(&bytes).unwrap();
    assert_eq!(result, SnowedValue::Array(vec![SnowedValue::Bool(true)]));
}

#[test]
fn forward_compat_unknown_object_subtypes_0x81_and_0x8f() {
    // 0x81 and 0x8F, the ends of the Object range → decode as Object
    for type_byte in [0x81u8, 0x8F] {
        let mut bytes = vec![type_byte];
        // key "x"
        bytes.push(0x01);
        bytes.push(b'x');
        // value Int64(1)
        bytes.push(0x04);
        bytes.extend_from_slice(&1i64.to_le_bytes());
        // terminate
        bytes.push(0x00);
        let mut expected = BTreeMap::new();
        expected.insert("x".to_string(), SnowedValue::Int64(1));
        assert_eq!(decode(&bytes).unwrap(), SnowedValue::Object(expected), "type byte 0x{type_byte:02X}");
    }
}

// ── Reserved type bytes 0x90–0xFE (§4.5) ────────────────────────────────────

#[test]
fn reserved_type_at_root() {
    for b in [0x90u8, 0xC0, 0xFE] {
        assert_eq!(decode(&[b]), Err(DecodeError::ReservedType(b)));
        // 0xC0 0x00 used to parse as an empty Object; it's never rounded down.
        assert_eq!(decode(&[b, 0x00]), Err(DecodeError::ReservedType(b)));
    }
}

#[test]
fn reserved_type_in_array() {
    for b in [0x90u8, 0xC0, 0xFE] {
        assert_eq!(decode(&[0x40, b, 0x00, 0xFF]), Err(DecodeError::ReservedType(b)));
        assert_eq!(decode(&[0x42, 0x03, b, 0x00, 0xFF]), Err(DecodeError::ReservedType(b)));
    }
}

#[test]
fn reserved_type_as_object_value() {
    for b in [0x90u8, 0xC0, 0xFE] {
        assert_eq!(decode(&[0x80, 0x01, b'x', b, 0x00, 0x00]), Err(DecodeError::ReservedType(b)));
    }
}

#[test]
fn reserved_type_in_key_value_array() {
    for b in [0x90u8, 0xC0, 0xFE] {
        // As the pair element itself.
        assert_eq!(decode(&[0x41, b, 0x00, 0xFF]), Err(DecodeError::ReservedType(b)));
        // As the key.
        assert_eq!(
            decode(&[0x41, 0x80, 0x01, b'k', b, 0x00, 0x01, b'v', 0x00, 0x00, 0xFF]),
            Err(DecodeError::ReservedType(b))
        );
        // As the value.
        assert_eq!(
            decode(&[0x41, 0x80, 0x01, b'k', 0x00, 0x01, b'v', b, 0x00, 0x00, 0xFF]),
            Err(DecodeError::ReservedType(b))
        );
    }
}

#[test]
fn reserved_range_key_length_is_an_ordinary_length() {
    // A key length of 0xC0 (192 bytes) is a key length, not a type byte.
    for len in [0x90usize, 0xC0, 0xFE] {
        let key = "k".repeat(len);
        let mut bytes = vec![0x80u8, len as u8];
        bytes.extend_from_slice(key.as_bytes());
        bytes.push(0x03);
        bytes.push(0x00);
        let mut expected = BTreeMap::new();
        expected.insert(key.clone(), SnowedValue::Bool(true));
        let value = SnowedValue::Object(expected);
        assert_eq!(decode(&bytes).unwrap(), value);
        assert_eq!(encode(&value).unwrap(), bytes);
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Error tests
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn error_unexpected_eof() {
    // Int64 type byte with only 4 bytes of payload (need 8)
    let bytes = [0x04u8, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(decode(&bytes), Err(DecodeError::UnexpectedEof));
}

#[test]
fn error_unexpected_sentinel_as_root() {
    assert_eq!(decode(&[0xFF]), Err(DecodeError::UnexpectedSentinel));
}

#[test]
fn error_invalid_utf8_string() {
    let mut bytes = vec![0x11u8];
    let payload = [0xFF, 0xFE]; // invalid UTF-8
    bytes.push(payload.len() as u8); // varuint: one byte below 128
    bytes.extend_from_slice(&payload);
    assert_eq!(decode(&bytes), Err(DecodeError::InvalidUtf8));
}

#[test]
fn error_uuid_wrong_length() {
    let mut bytes = vec![0x13u8];
    bytes.push(15); // varuint length
    bytes.extend_from_slice(&[0u8; 15]);
    assert_eq!(decode(&bytes), Err(DecodeError::InvalidUuidLength(15)));
}

#[test]
fn error_trailing_bytes() {
    let mut bytes = encode(&SnowedValue::Null).unwrap();
    bytes.push(0x00); // extra byte
    assert_eq!(decode(&bytes), Err(DecodeError::TrailingBytes));
}

#[test]
fn error_invalid_decimal_string() {
    // 0x12 payload with invalid UTF-8
    let mut bytes = vec![0x12u8];
    let payload = [0xFF, 0xFE];
    bytes.push(payload.len() as u8); // varuint: one byte below 128
    bytes.extend_from_slice(&payload);
    assert_eq!(decode(&bytes), Err(DecodeError::InvalidDecimalString));
}

#[test]
fn error_decimal_not_plain_notation() {
    for payload in ["abc", "1e5", "", "-", "1.", ".5", "+1", "12abc", "1.2.3", " 1", "\u{0661}"] {
        let mut bytes = vec![0x12u8];
        bytes.push(payload.len() as u8); // varuint: one byte below 128
        bytes.extend_from_slice(payload.as_bytes());
        assert_eq!(decode(&bytes), Err(DecodeError::InvalidDecimalString), "payload {payload:?}");
    }
}

#[test]
fn decimal_non_canonical_accepted() {
    let mut bytes = vec![0x12u8];
    bytes.push(4); // varuint length
    bytes.extend_from_slice(b"1.50");
    assert_eq!(decode(&bytes), Ok(SnowedValue::Decimal("1.50".to_string())));
}

#[test]
fn error_length_near_int32_max() {
    // varuint 0x7FFFFFFF, far more than the input holds.
    let bytes = [0x10u8, 0xFF, 0xFF, 0xFF, 0xFF, 0x07];
    assert_eq!(decode(&bytes), Err(DecodeError::UnexpectedEof));
}

/// Writes `v` as a minimal varuint (§3.3).
fn varuint(mut v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

#[test]
fn error_length_near_usize_max() {
    // `pos + count` would overflow here.
    let mut bytes = vec![0x10u8];
    bytes.extend_from_slice(&varuint(usize::MAX as u64 - 3));
    assert!(decode(&bytes).is_err());
}

#[test]
fn error_length_u64_max() {
    let mut bytes = vec![0x10u8];
    bytes.extend_from_slice(&varuint(u64::MAX));
    assert!(matches!(decode(&bytes), Err(DecodeError::UnexpectedEof | DecodeError::LengthOverflow)));
}

// ── varuint lengths (§3.3) ───────────────────────────────────────────────────

#[test]
fn binary_length_boundaries() {
    for (len, prefix) in [
        (0usize, vec![0x00u8]),
        (127, vec![0x7F]),
        (128, vec![0x80, 0x01]),
        (200, vec![0xC8, 0x01]),
        (16_383, vec![0xFF, 0x7F]),
        (16_384, vec![0x80, 0x80, 0x01]),
    ] {
        let value = SnowedValue::Binary(vec![0xAB; len]);
        let bytes = encode(&value).unwrap();
        assert_eq!(bytes[0], 0x10);
        assert_eq!(&bytes[1..1 + prefix.len()], prefix.as_slice(), "len {len}");
        assert_eq!(bytes.len(), 1 + prefix.len() + len);
        assert_eq!(decode(&bytes).unwrap(), value);
    }
}

#[test]
fn string_length_is_varuint() {
    assert_eq!(
        encode(&SnowedValue::String("hello".into())).unwrap(),
        [0x11, 0x05, b'h', b'e', b'l', b'l', b'o']
    );
}

#[test]
fn uuid_length_is_single_byte() {
    let bytes = encode(&SnowedValue::Uuid([7; 16])).unwrap();
    assert_eq!(bytes.len(), 18);
    assert_eq!(&bytes[..2], &[0x13, 0x10]);
}

#[test]
fn error_non_minimal_length() {
    // 5 as `85 00`, 0 as `80 00`, for every Binary-family type.
    for ty in [0x10u8, 0x11, 0x12, 0x14] {
        let mut bytes = vec![ty, 0x85, 0x00];
        bytes.extend_from_slice(b"12345");
        assert_eq!(decode(&bytes), Err(DecodeError::NonMinimalVarUint), "type {ty:#04x}");
        assert_eq!(decode(&[ty, 0x80, 0x00]), Err(DecodeError::NonMinimalVarUint), "type {ty:#04x}");
    }
}

#[test]
fn error_non_minimal_uuid_length() {
    let mut bytes = vec![0x13u8, 0x90, 0x00];
    bytes.extend_from_slice(&[0u8; 16]);
    assert_eq!(decode(&bytes), Err(DecodeError::NonMinimalVarUint));
}

#[test]
fn error_uuid_length_17() {
    let mut bytes = vec![0x13u8, 0x11];
    bytes.extend_from_slice(&[0u8; 17]);
    assert_eq!(decode(&bytes), Err(DecodeError::InvalidUuidLength(17)));
}

#[test]
fn error_varuint_overflow() {
    // 10th byte above 0x01.
    let mut bytes = vec![0x10u8];
    bytes.extend_from_slice(&[0xFF; 9]);
    bytes.push(0x02);
    assert_eq!(decode(&bytes), Err(DecodeError::VarUintOverflow));
    // 11 bytes.
    let mut bytes = vec![0x10u8];
    bytes.extend_from_slice(&[0x80; 10]);
    bytes.push(0x01);
    assert_eq!(decode(&bytes), Err(DecodeError::VarUintOverflow));
}

#[test]
fn error_varuint_truncated() {
    assert_eq!(decode(&[0x10]), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&[0x10, 0x80]), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&[0x11, 0xFF, 0xFF]), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&[0x13, 0x90]), Err(DecodeError::UnexpectedEof));
}

fn nested_arrays(depth: usize, inner: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x40u8; depth];
    bytes.extend_from_slice(inner);
    bytes.extend(core::iter::repeat_n(0xFFu8, depth));
    bytes
}

#[test]
fn depth_limit_allows_scalars_at_max_depth() {
    let mut value = decode(&nested_arrays(64, &[0x03])).unwrap();
    for _ in 0..64 {
        match value {
            SnowedValue::Array(mut elems) => value = elems.remove(0),
            other => panic!("expected array, got {other:?}"),
        }
    }
    assert_eq!(value, SnowedValue::Bool(true));
}

#[test]
fn error_depth_limit_exceeded() {
    assert_eq!(decode(&nested_arrays(65, &[])), Err(DecodeError::DepthLimitExceeded));
    // Objects count too.
    assert_eq!(decode(&nested_arrays(64, &[0x80, 0x00])), Err(DecodeError::DepthLimitExceeded));
}

#[test]
fn depth_limit_configurable() {
    assert_eq!(decode_with_max_depth(&nested_arrays(3, &[]), 2), Err(DecodeError::DepthLimitExceeded));
    assert!(decode_with_max_depth(&nested_arrays(100, &[]), 100).is_ok());
}

/// `depth` nested containers, alternating Object and Array, around a scalar.
fn nested_values(depth: usize) -> SnowedValue {
    let mut value = SnowedValue::Bool(true);
    for i in 0..depth {
        value = if i % 2 == 0 {
            let mut map = BTreeMap::new();
            map.insert("x".to_string(), value);
            SnowedValue::Object(map)
        } else {
            SnowedValue::Array(vec![value])
        };
    }
    value
}

#[test]
fn encode_depth_limit_allows_max_depth() {
    let value = nested_values(64);
    let bytes = encode(&value).unwrap();
    assert_eq!(decode(&bytes).unwrap(), value);
}

#[test]
fn error_encode_depth_limit_exceeded() {
    assert_eq!(encode(&nested_values(65)), Err(EncodeError::DepthLimitExceeded));
    assert_eq!(
        encode(&SnowedValue::Array(vec![nested_values(64)])),
        Err(EncodeError::DepthLimitExceeded)
    );
}

#[test]
fn encode_depth_limit_configurable() {
    assert!(encode_with_max_depth(&nested_values(3), 3).is_ok());
    assert_eq!(encode_with_max_depth(&nested_values(4), 3), Err(EncodeError::DepthLimitExceeded));
    let value = nested_values(100);
    let bytes = encode_with_max_depth(&value, 100).unwrap();
    assert_eq!(decode_with_max_depth(&bytes, 100).unwrap(), value);
}

#[test]
fn encode_depth_limit_ignores_scalars() {
    // A scalar root needs no depth; one container of scalars is depth 1.
    assert!(encode_with_max_depth(&SnowedValue::Int64(1), 0).is_ok());
    assert_eq!(encode_with_max_depth(&SnowedValue::Array(vec![]), 0), Err(EncodeError::DepthLimitExceeded));
    let flat = SnowedValue::Array(vec![SnowedValue::Null, SnowedValue::String("a".into())]);
    assert!(encode_with_max_depth(&flat, 1).is_ok());
}

#[test]
fn error_encode_empty_key() {
    let mut map = BTreeMap::new();
    map.insert(String::new(), SnowedValue::Null);
    assert_eq!(encode(&SnowedValue::Object(map)), Err(EncodeError::EmptyKey));
}

#[test]
fn error_encode_key_too_long() {
    let mut map = BTreeMap::new();
    map.insert("k".repeat(256), SnowedValue::Null);
    assert_eq!(encode(&SnowedValue::Object(map)), Err(EncodeError::KeyTooLong(256)));
}

#[test]
fn error_invalid_utf8_object_key() {
    // Object with a 2-byte key that is invalid UTF-8
    let mut bytes = vec![0x80u8, 0x02, 0xFF, 0xFE];
    // Need a value byte after the key; error happens at key validation
    bytes.push(0x00); // would be value type, but decode fails on the key first
    assert_eq!(decode(&bytes), Err(DecodeError::InvalidUtf8));
}

#[test]
fn object_sentinel_in_value_position() {
    // 0x80 + key "x" (len=1) + 0xFF in value position → terminates the object
    let bytes = [0x80u8, 0x01, b'x', 0xFF];
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Object(BTreeMap::new()));
}

// ────────────────────────────────────────────────────────────────────────────
// Key normalization (§6.1)
// ────────────────────────────────────────────────────────────────────────────

const NFC_E_ACUTE: &str = "\u{E9}"; // é, precomposed
const NFD_E_ACUTE: &str = "e\u{301}"; // e + combining acute

/// Bytes of an Object whose keys are given raw and whose values are all Null.
fn object_with_raw_keys(keys: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![0x80u8];
    for key in keys {
        bytes.push(key.len() as u8);
        bytes.extend_from_slice(key);
        bytes.push(0x00);
    }
    bytes.push(0x00);
    bytes
}

fn object_of(keys: &[&str]) -> SnowedValue {
    SnowedValue::Object(keys.iter().map(|k| (k.to_string(), SnowedValue::Null)).collect())
}

#[test]
fn ascii_keys_unaffected_by_normalization() {
    let value = object_of(&["a", "b", "Kelvin"]);
    assert_eq!(round_trip(&value), value);
}

#[test]
fn duplicate_raw_identical_keys_keep_last_value() {
    // Byte-identical duplicates aren't collisions; they follow §5.12.
    let bytes = [0x80u8, 0x01, b'a', 0x04, 1, 0, 0, 0, 0, 0, 0, 0, 0x01, b'a', 0x04, 2, 0, 0, 0, 0, 0, 0, 0, 0x00];
    let mut map = BTreeMap::new();
    map.insert("a".to_string(), SnowedValue::Int64(2));
    assert_eq!(decode(&bytes).unwrap(), SnowedValue::Object(map));
}

#[cfg(feature = "unicode-normalization")]
mod normalization {
    use super::*;

    #[test]
    fn nfd_key_decodes_as_nfc() {
        let bytes = object_with_raw_keys(&[NFD_E_ACUTE.as_bytes()]);
        assert_eq!(decode(&bytes).unwrap(), object_of(&[NFC_E_ACUTE]));
    }

    #[test]
    fn nfd_key_encodes_as_nfc() {
        let encoded = encode(&object_of(&[NFD_E_ACUTE])).unwrap();
        assert_eq!(encoded, object_with_raw_keys(&[NFC_E_ACUTE.as_bytes()]));
    }

    #[test]
    fn nfc_non_ascii_key_round_trips_unchanged() {
        let value = object_of(&[NFC_E_ACUTE, "日本"]);
        assert_eq!(round_trip(&value), value);
    }

    #[test]
    fn decode_nfc_and_nfd_forms_collide() {
        for keys in [
            [NFC_E_ACUTE.as_bytes(), NFD_E_ACUTE.as_bytes()],
            [NFD_E_ACUTE.as_bytes(), NFC_E_ACUTE.as_bytes()],
        ] {
            assert_eq!(
                decode(&object_with_raw_keys(&keys)),
                Err(DecodeError::KeyCollision(NFC_E_ACUTE.to_string()))
            );
        }
    }

    #[test]
    fn decode_raw_identical_nfd_duplicates_are_not_collisions() {
        let bytes = object_with_raw_keys(&[NFD_E_ACUTE.as_bytes(), NFD_E_ACUTE.as_bytes()]);
        assert_eq!(decode(&bytes).unwrap(), object_of(&[NFC_E_ACUTE]));
    }

    #[test]
    fn decode_ascii_key_collides_with_kelvin_sign() {
        // U+212A KELVIN SIGN normalizes to ASCII "K".
        let bytes = object_with_raw_keys(&[b"K", "\u{212A}".as_bytes()]);
        assert_eq!(decode(&bytes), Err(DecodeError::KeyCollision("K".to_string())));
    }

    #[test]
    fn encode_nfc_and_nfd_forms_collide() {
        assert_eq!(
            encode(&object_of(&[NFC_E_ACUTE, NFD_E_ACUTE])),
            Err(EncodeError::KeyCollision(NFC_E_ACUTE.to_string()))
        );
        assert_eq!(
            encode(&object_of(&["K", "\u{212A}"])),
            Err(EncodeError::KeyCollision("K".to_string()))
        );
    }

    #[test]
    fn encode_key_length_judged_after_normalization() {
        // 100 × (e + U+0301) is 300 bytes as written but 200 bytes in NFC.
        let shrinks = NFD_E_ACUTE.repeat(100);
        assert_eq!(shrinks.len(), 300);
        let encoded = encode(&object_of(&[&shrinks])).unwrap();
        assert_eq!(decode(&encoded).unwrap(), object_of(&[&NFC_E_ACUTE.repeat(100)]));

        // U+0958 is excluded from composition: NFC is U+0915 U+093C, so
        // 85 of them grow from 255 bytes to 510.
        let grows = "\u{958}".repeat(85);
        assert_eq!(grows.len(), 255);
        assert_eq!(encode(&object_of(&[&grows])), Err(EncodeError::KeyTooLong(510)));
    }

    #[test]
    fn encode_writes_normalized_keys_in_sorted_order() {
        // "f" sorts before "é" either way, but NFD "e\u{301}" sorts before "f"
        // as written; output is sorted by the normalized key.
        let encoded = encode(&object_of(&[NFD_E_ACUTE, "f"])).unwrap();
        assert_eq!(encoded, object_with_raw_keys(&[b"f", NFC_E_ACUTE.as_bytes()]));
    }

    #[test]
    fn decode_key_that_grows_past_255_bytes() {
        // A 255-byte key on the wire whose NFC form is 510 bytes is a decode
        // error, so every decoded key can be encoded again (§6.1).
        let raw = "\u{958}".repeat(85);
        assert_eq!(raw.len(), 255);
        assert_eq!(decode(&object_with_raw_keys(&[raw.as_bytes()])), Err(DecodeError::KeyTooLong(510)));
    }

    #[test]
    fn decode_key_that_shrinks_under_nfc() {
        // 85 × (e + U+0301) is 255 bytes on the wire, 170 in NFC.
        let raw = NFD_E_ACUTE.repeat(85);
        assert_eq!(raw.len(), 255);
        let decoded = decode(&object_with_raw_keys(&[raw.as_bytes()])).unwrap();
        assert_eq!(decoded, object_of(&[&NFC_E_ACUTE.repeat(85)]));
    }
}

#[cfg(not(feature = "unicode-normalization"))]
mod without_normalization {
    use super::*;

    #[test]
    fn non_ascii_key_is_a_decode_error() {
        for key in [NFC_E_ACUTE, NFD_E_ACUTE] {
            assert_eq!(
                decode(&object_with_raw_keys(&[key.as_bytes()])),
                Err(DecodeError::NonAsciiKeyWithoutNormalization)
            );
        }
    }

    #[test]
    fn non_ascii_key_is_an_encode_error() {
        for key in [NFC_E_ACUTE, NFD_E_ACUTE] {
            assert_eq!(encode(&object_of(&[key])), Err(EncodeError::NonAsciiKeyWithoutNormalization));
        }
    }

    #[test]
    fn non_ascii_string_values_are_fine() {
        let value = SnowedValue::String(NFD_E_ACUTE.to_string());
        assert_eq!(round_trip(&value), value);
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Decimal encoding (§5.9)
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn error_encode_non_finite_or_invalid_decimal() {
    for text in ["NaN", "nan", "sNaN", "Infinity", "-Infinity", "inf", "abc", "1e5", "", "-", ".5", "1.", "+1", " 1"] {
        assert_eq!(
            encode(&SnowedValue::Decimal(text.to_string())),
            Err(EncodeError::InvalidDecimal(text.to_string())),
            "text {text:?}"
        );
    }
}

#[test]
fn encode_writes_canonical_decimal() {
    for (text, canonical) in [
        ("1.50", "1.5"),
        ("1.000", "1"),
        ("007", "7"),
        ("-0", "0"),
        ("-0.000", "0"),
        ("00.010", "0.01"),
        ("-3.14159", "-3.14159"),
        ("123456789012345678901234567890123456789012345678901", "123456789012345678901234567890123456789012345678901"),
    ] {
        let bytes = encode(&SnowedValue::Decimal(text.to_string())).unwrap();
        assert_eq!(decode(&bytes).unwrap(), SnowedValue::Decimal(canonical.to_string()), "text {text:?}");
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Key-Value Array (0x41, §5.11.1)
// ────────────────────────────────────────────────────────────────────────────

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
}

/// A pair Object `{k: <key bytes>, v: <value bytes>}`.
fn pair(key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80, 0x01, b'k'];
    out.extend_from_slice(key);
    out.extend_from_slice(&[0x01, b'v']);
    out.extend_from_slice(value);
    out.push(0x00);
    out
}

fn kvarray(pairs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0x41];
    for p in pairs {
        out.extend_from_slice(p);
    }
    out.push(0xFF);
    out
}

const INT1: [u8; 9] = [0x04, 1, 0, 0, 0, 0, 0, 0, 0];
const INT2: [u8; 9] = [0x04, 2, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn kvarray_empty() {
    let v = SnowedValue::KeyValueArray(vec![]);
    assert_bytes(&v, "41 FF");
    assert_eq!(round_trip(&v), v);
}

#[test]
fn kvarray_spec_example_wire() {
    let v = SnowedValue::KeyValueArray(vec![
        (SnowedValue::Int64(1), SnowedValue::String("one".into())),
        (SnowedValue::Int64(2), SnowedValue::String("two".into())),
    ]);
    assert_bytes(
        &v,
        "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 11 03 6F 6E 65 00 \
         80 01 6B 04 02 00 00 00 00 00 00 00 01 76 11 03 74 77 6F 00 FF",
    );
    assert_eq!(round_trip(&v), v);
}

#[test]
fn kvarray_round_trip_keeps_order_and_key_types() {
    let mut obj_key = BTreeMap::new();
    obj_key.insert("id".to_string(), SnowedValue::Int64(7));
    let v = SnowedValue::KeyValueArray(vec![
        (SnowedValue::String("z".into()), SnowedValue::Null),
        (SnowedValue::Int64(1), SnowedValue::Bool(true)),
        (SnowedValue::String("1".into()), SnowedValue::Bool(false)),
        (SnowedValue::Object(obj_key), SnowedValue::Float64(1.5)),
        (SnowedValue::Array(vec![SnowedValue::Int64(1)]), SnowedValue::Null),
        (SnowedValue::Float64(0.0), SnowedValue::Int64(1)),
        (SnowedValue::Float64(-0.0), SnowedValue::Int64(2)),
        (SnowedValue::KeyValueArray(vec![]), SnowedValue::KeyValueArray(vec![
            (SnowedValue::Null, SnowedValue::Null),
        ])),
    ]);
    assert_eq!(round_trip(&v), v);
}

#[test]
fn kvarray_string_key_not_normalized_and_unlimited() {
    let long = "x".repeat(300);
    let v = SnowedValue::KeyValueArray(vec![
        (SnowedValue::String("cafe\u{301}".into()), SnowedValue::Int64(1)),
        (SnowedValue::String(long), SnowedValue::Int64(2)),
    ]);
    assert_eq!(round_trip(&v), v);
}

#[test]
fn kvarray_is_distinct_from_array() {
    let array = SnowedValue::Array(vec![]);
    let kv = SnowedValue::KeyValueArray(vec![]);
    assert_ne!(array, kv);
    assert_eq!(encode(&array).unwrap(), [0x40, 0xFF]);
    assert_eq!(encode(&kv).unwrap(), [0x41, 0xFF]);
}

#[test]
fn kvarray_accepts_v_before_k() {
    let mut p = vec![0x80, 0x01, b'v'];
    p.extend_from_slice(&INT2);
    p.extend_from_slice(&[0x01, b'k']);
    p.extend_from_slice(&INT1);
    p.push(0x00);
    assert_eq!(
        decode(&kvarray(&[p])).unwrap(),
        SnowedValue::KeyValueArray(vec![(SnowedValue::Int64(1), SnowedValue::Int64(2))])
    );
}

#[test]
fn kvarray_invalid_pairs() {
    // Element not an Object.
    assert_eq!(decode(&kvarray(&[INT1.to_vec()])), Err(DecodeError::InvalidKeyValuePair));
    // Missing v / missing k.
    let mut no_v = vec![0x80, 0x01, b'k'];
    no_v.extend_from_slice(&INT1);
    no_v.push(0x00);
    assert_eq!(decode(&kvarray(&[no_v])), Err(DecodeError::InvalidKeyValuePair));
    let mut no_k = vec![0x80, 0x01, b'v'];
    no_k.extend_from_slice(&INT1);
    no_k.push(0x00);
    assert_eq!(decode(&kvarray(&[no_k])), Err(DecodeError::InvalidKeyValuePair));
    // Extra key.
    let mut extra = pair(&INT1, &INT2);
    extra.pop();
    extra.extend_from_slice(&[0x01, b'x', 0x00, 0x00]);
    assert_eq!(decode(&kvarray(&[extra])), Err(DecodeError::InvalidKeyValuePair));
    // k twice.
    let mut twice = pair(&INT1, &INT2);
    twice.pop();
    twice.extend_from_slice(&[0x01, b'k', 0x00, 0x00]);
    assert_eq!(decode(&kvarray(&[twice])), Err(DecodeError::InvalidKeyValuePair));
    // Sentinel in the value position of k: no key value.
    assert_eq!(decode(&kvarray(&[vec![0x80, 0x01, b'k', 0xFF]])), Err(DecodeError::InvalidKeyValuePair));
}

#[test]
fn kvarray_duplicate_keys_rejected_on_decode() {
    let dup = kvarray(&[pair(&INT1, &INT1), pair(&INT1, &INT2)]);
    assert_eq!(decode(&dup), Err(DecodeError::DuplicateMapKey));
    // Decimal keys compare by canonical string: "1.50" == "1.5".
    let d1 = hex("12 04 31 2E 35 30");
    let d2 = hex("12 03 31 2E 35");
    assert_eq!(decode(&kvarray(&[pair(&d1, &INT1), pair(&d2, &INT2)])), Err(DecodeError::DuplicateMapKey));
    // Object keys with the same entries written in a different order are equal.
    let o1 = hex("80 01 61 04 01 00 00 00 00 00 00 00 01 62 04 02 00 00 00 00 00 00 00 00");
    let o2 = hex("80 01 62 04 02 00 00 00 00 00 00 00 01 61 04 01 00 00 00 00 00 00 00 00");
    assert_eq!(decode(&kvarray(&[pair(&o1, &INT1), pair(&o2, &INT2)])), Err(DecodeError::DuplicateMapKey));
    // Int64 1 and UInt64 1 are different Snowed types: distinct keys.
    let u1 = hex("05 01 00 00 00 00 00 00 00");
    assert!(decode(&kvarray(&[pair(&INT1, &INT1), pair(&u1, &INT2)])).is_ok());
}

#[test]
fn kvarray_duplicate_keys_rejected_on_encode() {
    let v = SnowedValue::KeyValueArray(vec![
        (SnowedValue::Int64(1), SnowedValue::Null),
        (SnowedValue::Int64(1), SnowedValue::Null),
    ]);
    assert_eq!(encode(&v), Err(EncodeError::DuplicateMapKey));
    // Decimals compare canonically.
    let v = SnowedValue::KeyValueArray(vec![
        (SnowedValue::Decimal("1.50".into()), SnowedValue::Null),
        (SnowedValue::Decimal("1.5".into()), SnowedValue::Null),
    ]);
    assert_eq!(encode(&v), Err(EncodeError::DuplicateMapKey));
}

#[test]
fn kvarray_pairs_count_toward_depth() {
    // Root Key-Value Array (depth 1), pair Object (depth 2), Array value (depth 3).
    let v = SnowedValue::KeyValueArray(vec![(SnowedValue::Null, SnowedValue::Array(vec![]))]);
    assert!(encode_with_max_depth(&v, 3).is_ok());
    assert_eq!(encode_with_max_depth(&v, 2), Err(EncodeError::DepthLimitExceeded));
    let bytes = encode(&v).unwrap();
    assert!(decode_with_max_depth(&bytes, 3).is_ok());
    assert_eq!(decode_with_max_depth(&bytes, 2), Err(DecodeError::DepthLimitExceeded));
    // A scalar value inside a pair needs only two levels.
    let flat = encode(&SnowedValue::KeyValueArray(vec![(SnowedValue::Null, SnowedValue::Null)])).unwrap();
    assert!(decode_with_max_depth(&flat, 2).is_ok());
    assert_eq!(decode_with_max_depth(&flat, 1), Err(DecodeError::DepthLimitExceeded));
}

#[test]
fn kvarray_debug_output() {
    let v = SnowedValue::KeyValueArray(vec![(SnowedValue::Int64(1), SnowedValue::Null)]);
    assert_eq!(format!("{v:?}"), "KeyValueArray([(Int64(1), Null)])");
}
