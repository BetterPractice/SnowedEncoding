//! Spec 0.4 format features: the two Binary-family forms (§5.7.1), reserved
//! and Vector element type bytes (§4.5), the Document Header (§7.3) and
//! encoding targets (§7.4).

use std::collections::BTreeMap;

use snowed::{
    decode, decode_document, decode_prefix, encode, encode_with_options, DecodeError, EncodeOptions,
    EncodingTarget, SnowedValue, DEFAULT_MAX_DEPTH,
};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
}

/// A fixed-length (legacy) Binary-family value: type, 8-byte LE length, payload.
fn fixed(ty: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![ty];
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// A varuint-length Binary-family value (payloads under 128 bytes).
fn var(ty: u8, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() < 128);
    let mut out = vec![ty, payload.len() as u8];
    out.extend_from_slice(payload);
    out
}

fn array(elements: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0x40];
    for e in elements {
        out.extend_from_slice(e);
    }
    out.push(0xFF);
    out
}

fn object(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0x80];
    for (k, v) in entries {
        out.push(k.len() as u8);
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v);
    }
    out.push(0x00);
    out
}

fn pair(k: &[u8], v: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80, 0x01, b'k'];
    out.extend_from_slice(k);
    out.extend_from_slice(&[0x01, b'v']);
    out.extend_from_slice(v);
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

const UUID: [u8; 16] = [
    0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4, 0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00,
];
const NULL: [u8; 1] = [0x00];

fn bare() -> EncodeOptions {
    EncodeOptions::new().write_header(false)
}

fn legacy() -> EncodeOptions {
    EncodeOptions::new().target(EncodingTarget::V0_3)
}

// ── Both Binary-family forms (§5.7.1) ────────────────────────────────────────

#[test]
fn both_forms_decode_identically() {
    let cases: [(u8, &[u8], SnowedValue); 4] = [
        (0x10, &[0xDE, 0xAD], SnowedValue::Binary(vec![0xDE, 0xAD])),
        (0x11, b"hello", SnowedValue::String("hello".into())),
        (0x12, b"-1.50", SnowedValue::Decimal("-1.50".into())),
        (0x13, &UUID, SnowedValue::Uuid(UUID)),
    ];
    for (ty, payload, expected) in cases {
        assert_eq!(decode(&fixed(ty, payload)).unwrap(), expected, "fixed 0x{ty:02X}");
        assert_eq!(decode(&var(ty + 0x80, payload)).unwrap(), expected, "varuint 0x{:02X}", ty + 0x80);
    }
}

#[test]
fn empty_payloads_in_both_forms() {
    assert_eq!(decode(&hex("10 00 00 00 00 00 00 00 00")).unwrap(), SnowedValue::Binary(vec![]));
    assert_eq!(decode(&hex("90 00")).unwrap(), SnowedValue::Binary(vec![]));
    assert_eq!(decode(&hex("11 00 00 00 00 00 00 00 00")).unwrap(), SnowedValue::String(String::new()));
    assert_eq!(decode(&hex("91 00")).unwrap(), SnowedValue::String(String::new()));
}

#[test]
fn unknown_subtypes_round_down_in_both_forms() {
    // 0x94 is Vector, still a draft and not implemented: it rounds down too.
    for ty in [0x14u8, 0x3F] {
        assert_eq!(decode(&fixed(ty, b"ab")).unwrap(), SnowedValue::Binary(b"ab".to_vec()), "0x{ty:02X}");
    }
    for ty in [0x94u8, 0x95, 0xAF] {
        assert_eq!(decode(&var(ty, b"ab")).unwrap(), SnowedValue::Binary(b"ab".to_vec()), "0x{ty:02X}");
    }
}

#[test]
fn forms_mix_in_one_document() {
    let doc = array(&[
        fixed(0x11, b"a"),
        var(0x91, b"b"),
        object(&[("x", fixed(0x13, &UUID)), ("y", var(0x92, b"2.5"))]),
        kvarray(&[pair(&var(0x91, b"k"), &fixed(0x10, &[1]))]),
    ]);
    let mut obj = BTreeMap::new();
    obj.insert("x".to_string(), SnowedValue::Uuid(UUID));
    obj.insert("y".to_string(), SnowedValue::Decimal("2.5".into()));
    let expected = SnowedValue::Array(vec![
        SnowedValue::String("a".into()),
        SnowedValue::String("b".into()),
        SnowedValue::Object(obj),
        SnowedValue::KeyValueArray(vec![(SnowedValue::String("k".into()), SnowedValue::Binary(vec![1]))]),
    ]);
    assert_eq!(decode(&doc).unwrap(), expected);
}

#[test]
fn same_key_in_both_forms_is_a_duplicate_map_key() {
    let doc = kvarray(&[pair(&fixed(0x11, b"a"), &NULL), pair(&var(0x91, b"a"), &NULL)]);
    assert_eq!(decode(&doc), Err(DecodeError::DuplicateMapKey));
}

#[test]
fn fixed_form_validation() {
    assert_eq!(decode(&fixed(0x11, &[0xFF])), Err(DecodeError::InvalidUtf8));
    assert_eq!(decode(&fixed(0x12, b"1e5")), Err(DecodeError::InvalidDecimalString));
    assert_eq!(decode(&fixed(0x13, &[0; 15])), Err(DecodeError::InvalidUuidLength(15)));
    assert_eq!(decode(&fixed(0x13, &[0; 17])), Err(DecodeError::InvalidUuidLength(17)));
    // Length larger than the input, or a truncated length field.
    assert_eq!(decode(&hex("10 05 00 00 00 00 00 00 00 AA")), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&hex("10 05 00 00")), Err(DecodeError::UnexpectedEof));
    assert!(matches!(
        decode(&hex("10 FF FF FF FF FF FF FF FF")),
        Err(DecodeError::UnexpectedEof | DecodeError::LengthOverflow)
    ));
    // The fixed form has no minimal-length rule: a length of 0x80 is fine.
    let payload = [7u8; 0x80];
    assert_eq!(decode(&fixed(0x10, &payload)).unwrap(), SnowedValue::Binary(payload.to_vec()));
}

// ── Encoding targets (§7.4) and the Document Header (§7.3) ──────────────────

fn sample() -> SnowedValue {
    let mut obj = BTreeMap::new();
    obj.insert("b".to_string(), SnowedValue::Binary(vec![0xDE, 0xAD]));
    obj.insert("d".to_string(), SnowedValue::Decimal("1.5".into()));
    obj.insert("s".to_string(), SnowedValue::String("hi".into()));
    obj.insert("u".to_string(), SnowedValue::Uuid(UUID));
    SnowedValue::Array(vec![SnowedValue::Object(obj), SnowedValue::Int64(1)])
}

fn sample_bytes(target: EncodingTarget) -> Vec<u8> {
    let bin = |ty: u8, p: &[u8]| match target {
        EncodingTarget::V0_4 => var(ty + 0x80, p),
        EncodingTarget::V0_3 => fixed(ty, p),
    };
    array(&[
        object(&[
            ("b", bin(0x10, &[0xDE, 0xAD])),
            ("d", bin(0x12, b"1.5")),
            ("s", bin(0x11, b"hi")),
            ("u", bin(0x13, &UUID)),
        ]),
        hex("04 01 00 00 00 00 00 00 00"),
    ])
}

#[test]
fn default_encoding_is_target_0_4_with_header() {
    let mut expected = hex("FE 01");
    expected.extend(sample_bytes(EncodingTarget::V0_4));
    assert_eq!(encode(&sample()).unwrap(), expected);
    assert_eq!(encode_with_options(&sample(), &EncodeOptions::default()).unwrap(), expected);
    assert_eq!(encode(&SnowedValue::String("hello".into())).unwrap(), hex("FE 01 91 05 68 65 6C 6C 6F"));
    assert_eq!(encode(&SnowedValue::Null).unwrap(), hex("FE 01 00"));
}

#[test]
fn header_can_be_suppressed() {
    assert_eq!(encode_with_options(&sample(), &bare()).unwrap(), sample_bytes(EncodingTarget::V0_4));
    assert_eq!(encode_with_options(&SnowedValue::Null, &bare()).unwrap(), [0x00]);
}

#[test]
fn target_0_3_writes_fixed_lengths_and_no_header() {
    assert_eq!(encode_with_options(&sample(), &legacy()).unwrap(), sample_bytes(EncodingTarget::V0_3));
    // Asking for a header changes nothing: 0.3 never has one.
    assert_eq!(
        encode_with_options(&sample(), &legacy().write_header(true)).unwrap(),
        sample_bytes(EncodingTarget::V0_3)
    );
    assert_eq!(
        encode_with_options(&SnowedValue::String("hi".into()), &legacy()).unwrap(),
        hex("11 02 00 00 00 00 00 00 00 68 69")
    );
    // Key-Value Array keys and values use the target's form too.
    let kv = SnowedValue::KeyValueArray(vec![(SnowedValue::String("k".into()), SnowedValue::Binary(vec![]))]);
    assert_eq!(
        encode_with_options(&kv, &legacy()).unwrap(),
        kvarray(&[pair(&fixed(0x11, b"k"), &fixed(0x10, &[]))])
    );
}

#[test]
fn both_targets_round_trip() {
    for options in [EncodeOptions::new(), bare(), legacy()] {
        let bytes = encode_with_options(&sample(), &options).unwrap();
        assert_eq!(decode(&bytes).unwrap(), sample(), "{options:?}");
    }
}

#[test]
fn target_parses_from_version_string_only() {
    assert_eq!("0.4".parse::<EncodingTarget>(), Ok(EncodingTarget::V0_4));
    assert_eq!("0.3".parse::<EncodingTarget>(), Ok(EncodingTarget::V0_3));
    for bad in ["", "0.2", "0.5", "1.0", "0.4.0", " 0.4", "0.3 ", "v0.4", "latest"] {
        let err = bad.parse::<EncodingTarget>().unwrap_err();
        assert_eq!(err.0, bad);
        assert!(err.to_string().contains("unsupported"), "{err}");
    }
    assert_eq!(EncodingTarget::default(), EncodingTarget::V0_4);
    assert_eq!(EncodingTarget::V0_4.to_string(), "0.4");
    assert_eq!(EncodingTarget::V0_3.as_str(), "0.3");
    assert_eq!(EncodingTarget::V0_4.revision(), Some(1));
    assert_eq!(EncodingTarget::V0_3.revision(), None);
}

#[test]
fn options_defaults() {
    let o = EncodeOptions::default();
    assert_eq!(o.target, EncodingTarget::V0_4);
    assert!(o.write_header);
    assert_eq!(o.max_depth, DEFAULT_MAX_DEPTH);
    assert_eq!(o, EncodeOptions::new());
}

#[test]
fn header_is_written_once_however_deep() {
    // Nested containers, map keys that are containers (compared through a
    // separate canonical encoding) and every Binary-family type.
    let inner = sample();
    let kv = SnowedValue::KeyValueArray(vec![
        (inner.clone(), inner.clone()),
        (SnowedValue::Array(vec![inner.clone()]), SnowedValue::Null),
    ]);
    let value = SnowedValue::Array(vec![kv.clone(), SnowedValue::Array(vec![kv])]);
    let with = encode(&value).unwrap();
    let without = encode_with_options(&value, &bare()).unwrap();
    assert_eq!(&with[..2], &[0xFE, 0x01]);
    assert_eq!(&with[2..], without.as_slice());
    assert_eq!(decode(&with).unwrap(), value);
}

// ── Reserved and Vector element type bytes (§4.5) ───────────────────────────

const INVALID: [u8; 9] = [0xB0, 0xC0, 0xDF, 0xE0, 0xE7, 0xEF, 0xF0, 0xFA, 0xFD];

/// Every position a value is expected in, with `b` there.
fn value_positions(b: u8) -> Vec<Vec<u8>> {
    // Followed by a plausible payload, so the error can't be EOF.
    let v = vec![b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut kv_elem = vec![0x41, b];
    kv_elem.extend_from_slice(&[0x01, b'k', 0x00, 0x01, b'v', 0x00, 0x00, 0xFF]);
    vec![
        v.clone(),
        array(std::slice::from_ref(&v)),
        array(&[NULL.to_vec(), v.clone()]),
        object(&[("x", v.clone())]),
        kvarray(&[pair(&v, &NULL)]),
        kvarray(&[pair(&NULL, &v)]),
        kv_elem,
        array(&[array(&[object(&[("y", v)])])]),
    ]
}

#[test]
fn reserved_and_vector_element_types_are_rejected_everywhere() {
    for b in INVALID {
        for doc in value_positions(b) {
            assert_eq!(decode(&doc), Err(DecodeError::ReservedType(b)), "{doc:02X?}");
            // Also after a header.
            let mut with_header = hex("FE 01");
            with_header.extend_from_slice(&doc);
            assert_eq!(decode(&with_header), Err(DecodeError::ReservedType(b)), "{with_header:02X?}");
        }
    }
}

#[test]
fn object_range_ends_at_0x8f() {
    for b in [0x80u8, 0x81, 0x8F] {
        assert_eq!(decode(&[b, 0x00]).unwrap(), SnowedValue::Object(BTreeMap::new()), "0x{b:02X}");
    }
    // 0x90 is now the Binary family: `90 00` is an empty Binary.
    assert_eq!(decode(&[0x90, 0x00]).unwrap(), SnowedValue::Binary(vec![]));
}

#[test]
fn high_key_lengths_are_still_key_lengths() {
    for len in [0x90usize, 0xAF, 0xB0, 0xC0, 0xE0, 0xFE, 0xFF] {
        let key = "k".repeat(len);
        let mut doc = vec![0x80, len as u8];
        doc.extend_from_slice(key.as_bytes());
        doc.extend_from_slice(&NULL);
        doc.push(0x00);
        let mut expected = BTreeMap::new();
        expected.insert(key.clone(), SnowedValue::Null);
        assert_eq!(decode(&doc).unwrap(), SnowedValue::Object(expected.clone()), "key length {len}");
        // And the encoder writes them back the same way.
        assert_eq!(encode_with_options(&SnowedValue::Object(expected), &bare()).unwrap(), doc);
    }
}

// ── Document Header (§7.3) ───────────────────────────────────────────────────

#[test]
fn header_with_any_revision_is_accepted() {
    for (rev, bytes) in [(0u64, "00"), (1, "01"), (2, "02"), (127, "7F"), (128, "80 01"), (u64::MAX, "FF FF FF FF FF FF FF FF FF 01")] {
        let mut doc = hex("FE");
        doc.extend(hex(bytes));
        doc.extend(hex("91 02 68 69"));
        let parsed = decode_document(&doc, DEFAULT_MAX_DEPTH).unwrap();
        assert_eq!(parsed.revision, Some(rev));
        assert_eq!(parsed.value, SnowedValue::String("hi".into()));
        assert_eq!(decode(&doc).unwrap(), SnowedValue::String("hi".into()));
    }
}

#[test]
fn no_header_means_no_revision() {
    let parsed = decode_document(&hex("91 02 68 69"), DEFAULT_MAX_DEPTH).unwrap();
    assert_eq!(parsed.revision, None);
    // Legacy data under a header is fine too: the header never changes parsing.
    let parsed = decode_document(&hex("FE 01 11 02 00 00 00 00 00 00 00 68 69"), DEFAULT_MAX_DEPTH).unwrap();
    assert_eq!((parsed.revision, parsed.value), (Some(1), SnowedValue::String("hi".into())));
}

#[test]
fn malformed_header_revision_is_an_error() {
    assert_eq!(decode(&hex("FE 80 00 00")), Err(DecodeError::NonMinimalVarUint));
    assert_eq!(decode(&hex("FE 81 00 00")), Err(DecodeError::NonMinimalVarUint));
    assert_eq!(decode(&hex("FE FF FF FF FF FF FF FF FF FF 02 00")), Err(DecodeError::VarUintOverflow));
    assert_eq!(decode(&hex("FE 80")), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&hex("FE")), Err(DecodeError::UnexpectedEof));
}

#[test]
fn header_must_be_followed_by_a_value() {
    assert_eq!(decode(&hex("FE 01")), Err(DecodeError::UnexpectedEof));
    assert_eq!(decode(&hex("FE 00")), Err(DecodeError::UnexpectedEof));
}

#[test]
fn header_followed_by_trailing_bytes_is_an_error() {
    assert_eq!(decode(&hex("FE 01 00 00")), Err(DecodeError::TrailingBytes));
}

#[test]
fn header_anywhere_but_the_root_is_an_error() {
    // A second header straight after the first.
    assert_eq!(decode(&hex("FE 01 FE 01 00")), Err(DecodeError::UnexpectedHeader));
    assert_eq!(decode(&hex("FE 00 FE 00 00")), Err(DecodeError::UnexpectedHeader));
    // Nested, with and without a root header. (The first position is the
    // root itself, where 0xFE is a header; with one before it, it's a second.)
    for (i, doc) in value_positions(0xFE).into_iter().enumerate() {
        if i > 0 {
            assert_eq!(decode(&doc), Err(DecodeError::UnexpectedHeader), "{doc:02X?}");
        }
        let mut with_header = hex("FE 01");
        with_header.extend_from_slice(&doc);
        assert_eq!(decode(&with_header), Err(DecodeError::UnexpectedHeader), "{with_header:02X?}");
    }
}

#[test]
fn header_counts_for_no_depth() {
    let mut deep = vec![0x40; 64];
    deep.extend(vec![0xFF; 64]);
    let mut with_header = hex("FE 01");
    with_header.extend_from_slice(&deep);
    assert!(decode(&with_header).is_ok());
}

// ── Several values in one buffer (§7.1) ──────────────────────────────────────

#[test]
fn decode_prefix_reads_consecutive_values_with_their_headers() {
    let values = [SnowedValue::Int64(1), sample(), SnowedValue::String("x".into()), SnowedValue::Null];
    let mut stream = Vec::new();
    stream.extend(encode(&values[0]).unwrap()); // header
    stream.extend(encode(&values[1]).unwrap()); // header
    stream.extend(encode_with_options(&values[2], &bare()).unwrap()); // no header
    stream.extend(hex("FE 07")); // a header naming another revision
    stream.extend(encode_with_options(&values[3], &legacy()).unwrap());

    let mut rest = &stream[..];
    let mut got = Vec::new();
    while !rest.is_empty() {
        let (doc, used) = decode_prefix(rest, DEFAULT_MAX_DEPTH).unwrap();
        got.push((doc.revision, doc.value));
        rest = &rest[used..];
    }
    assert_eq!(
        got,
        [
            (Some(1), values[0].clone()),
            (Some(1), values[1].clone()),
            (None, values[2].clone()),
            (Some(7), values[3].clone()),
        ]
    );
}

#[test]
fn decode_prefix_stops_at_the_end_of_the_root_value() {
    // The bytes after the value are not read, even when they're invalid.
    let (doc, used) = decode_prefix(&hex("FE 01 03 C0 FE FE"), DEFAULT_MAX_DEPTH).unwrap();
    assert_eq!((doc.revision, doc.value, used), (Some(1), SnowedValue::Bool(true), 3));
    let (_, used) = decode_prefix(&hex("90 01 AA FE 01"), DEFAULT_MAX_DEPTH).unwrap();
    assert_eq!(used, 3);
    // A header belongs to the value after it, so a stream can't end with one.
    assert_eq!(decode_prefix(&hex("FE 01"), DEFAULT_MAX_DEPTH), Err(DecodeError::UnexpectedEof));
}
