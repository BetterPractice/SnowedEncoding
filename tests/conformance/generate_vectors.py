#!/usr/bin/env python3
"""Generate the Snowed conformance vectors in tests/conformance/vectors/.

The bytes are built directly with `struct` from the wire format in spec/snowed-spec.md, so the
vectors don't depend on any implementation's encoder. Standard library only (Python 3.8+).

Usage:
    python3 tests/conformance/generate_vectors.py [output_dir]

output_dir defaults to the vectors/ directory next to this script. Edit the case lists below and
re-run to change the suite; commit the regenerated JSON alongside the script change.
"""
import base64, json, struct, sys, uuid
from pathlib import Path

OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent / "vectors"

def i64(n): return bytes([0x04]) + struct.pack("<q", n)
def u64(n): return bytes([0x05]) + struct.pack("<Q", n)
def f64(x, ty=0x08): return bytes([ty]) + struct.pack("<d", x)
def uleb(n):
    """Minimal unsigned LEB128 (spec §3.3)."""
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        out.append(b | (0x80 if n else 0))
        if not n:
            return bytes(out)
def blob(ty, b):
    """Binary-family value. 0x10–0x3F: legacy fixed 8-byte length (§5.7.1). 0x90–0xAF: varuint length."""
    if 0x10 <= ty < 0x40:
        return bytes([ty]) + struct.pack("<Q", len(b)) + b
    assert 0x90 <= ty < 0xB0, hex(ty)
    return bytes([ty]) + uleb(len(b)) + b
def header(rev=1): return b"\xFE" + uleb(rev)
def arr(*els, ty=0x40): return bytes([ty]) + b"".join(els) + b"\xff"
def key(k): kb = k.encode(); return bytes([len(kb)]) + kb
def obj(*pairs, ty=0x80): return bytes([ty]) + b"".join(key(k) + v for k, v in pairs) + b"\x00"
def pair(k, v): return obj(("k", k), ("v", v))
def kv(*pairs): return b"\x41" + b"".join(pair(k, v) for k, v in pairs) + b"\xff"

def hx(b): return " ".join(f"{x:02X}" for x in b)

def intval(n): return n if abs(n) <= 2**53 else str(n)

N = {"type": "null", "value": None}
def B(v): return {"type": "bool", "value": v}
def I(n): return {"type": "int64", "value": intval(n)}
def U(n): return {"type": "uint64", "value": intval(n)}
def F(x): return {"type": "float64", "value": x}
def D(ms): return {"type": "datetime", "value": ms}
def BIN(b): return {"type": "binary", "value": base64.b64encode(b).decode()}
def S(s): return {"type": "string", "value": s}
def DEC(s): return {"type": "decimal", "value": s}
def UU(s): return {"type": "uuid", "value": s}
def A(*v): return {"type": "array", "value": list(v)}
def O(**kv): return {"type": "object", "value": kv}
def Od(d): return {"type": "object", "value": d}
def KV(*pairs): return {"type": "kvarray", "value": [{"k": k, "v": v} for k, v in pairs]}
def nest(depth, inner):
    for _ in range(depth):
        inner = A(inner)
    return inner

def case(name, desc, data, decoded=None, canonical=True, error=False, target=None, header=False):
    """target / header: the encoder options a canonical re-encode uses (§7.4). Defaults: target 0.4,
    Document Header suppressed."""
    c = {"name": name, "description": desc, "hex": hx(data)}
    if error:
        c["error"] = True
    else:
        c["decoded"] = decoded
        if not canonical:
            c["canonical"] = False
        if target is not None:
            c["target"] = target
        if header:
            c["header"] = True
    return c

suites = {}

suites["null"] = [case("null", "Null value (0x00)", b"\x00", N)]

suites["boolean"] = [
    case("false", "Boolean False (0x02)", b"\x02", B(False)),
    case("true", "Boolean True (0x03)", b"\x03", B(True)),
]

suites["int64"] = [
    case("zero", "Int64 0", i64(0), I(0)),
    case("positive", "Int64 42 (spec §5.3 example)", i64(42), I(42)),
    case("negative_one", "Int64 -1 (spec §5.3 example)", i64(-1), I(-1)),
    case("byte_order", "Int64 0x0102030405060708 checks little-endian layout", i64(0x0102030405060708), I(0x0102030405060708)),
    case("max_safe_double", "Int64 2^53", i64(2**53), I(2**53)),
    case("above_safe_double", "Int64 2^53 + 1 (not representable as a double)", i64(2**53 + 1), I(2**53 + 1)),
    case("max", "Int64 max", i64(2**63 - 1), I(2**63 - 1)),
    case("min", "Int64 min", i64(-2**63), I(-2**63)),
]

suites["uint64"] = [
    case("zero", "UInt64 0", u64(0), U(0)),
    case("positive", "UInt64 42", u64(42), U(42)),
    case("int64_max", "UInt64 equal to Int64 max", u64(2**63 - 1), U(2**63 - 1)),
    case("above_int64_max", "UInt64 2^63 (exceeds Int64 range)", u64(2**63), U(2**63)),
    case("max", "UInt64 max (spec §5.4 example)", u64(2**64 - 1), U(2**64 - 1)),
]

suites["float64"] = [
    case("zero", "Float64 0.0", f64(0.0), F(0.0)),
    case("negative_zero", "Float64 -0.0 (sign bit set)", f64(-0.0), F("-0")),
    case("pi_approx", "Float64 3.14 (spec §5.5 example)", f64(3.14), F(3.14)),
    case("negative", "Float64 -1.5", f64(-1.5), F(-1.5)),
    case("max", "Largest finite Float64", f64(1.7976931348623157e308), F(1.7976931348623157e308)),
    case("min_subnormal", "Smallest positive subnormal Float64", f64(5e-324), F(5e-324)),
    case("infinity", "Positive infinity", f64(float("inf")), F("Infinity")),
    case("negative_infinity", "Negative infinity", f64(float("-inf")), F("-Infinity")),
    case("nan", "Quiet NaN (0x7FF8000000000000)", bytes([0x08]) + struct.pack("<Q", 0x7FF8000000000000), F("NaN")),
]

suites["datetime"] = [
    case("epoch", "Unix epoch", f64(0.0, 0x09), D(0)),
    case("modern", "2023-11-14T22:13:20Z", f64(1700000000000.0, 0x09), D(1700000000000)),
    case("with_millis", "2001-09-09T01:46:40.123Z", f64(1000000000123.0, 0x09), D(1000000000123)),
    case("before_epoch", "1969-12-31T00:00:00Z (negative)", f64(-86400000.0, 0x09), D(-86400000)),
]

suites["binary"] = [
    case("empty", "Empty binary (spec §5.7 example)", blob(0x90, b""), BIN(b"")),
    case("deadbeef", "Bytes DE AD BE EF (spec §5.7 example)", blob(0x90, bytes.fromhex("DEADBEEF")), BIN(bytes.fromhex("DEADBEEF"))),
    case("all_byte_values", "Bytes 00 through FF (length 256 = 80 02)", blob(0x90, bytes(range(256))), BIN(bytes(range(256)))),
    case("length_127", "Longest 1-byte length (7F)", blob(0x90, b"\x5A" * 127), BIN(b"\x5A" * 127)),
    case("length_128", "Shortest 2-byte length (80 01)", blob(0x90, b"\x5A" * 128), BIN(b"\x5A" * 128)),
    case("length_300", "Length 300 (AC 02, spec §3.3 example)", blob(0x90, bytes(i % 251 for i in range(300))), BIN(bytes(i % 251 for i in range(300)))),
    case("length_16383", "Longest 2-byte length (FF 7F)", blob(0x90, b"\xA5" * 16383), BIN(b"\xA5" * 16383)),
    case("length_16384", "Shortest 3-byte length (80 80 01)", blob(0x90, b"\xA5" * 16384), BIN(b"\xA5" * 16384)),
]

uni = "Snowed ❄ 雪 café \U0001F600"
suites["string"] = [
    case("empty", "Empty string", blob(0x91, b""), S("")),
    case("hello", "ASCII string (spec §5.8 example)", blob(0x91, b"hello"), S("hello")),
    case("unicode", "Multi-byte UTF-8: 2-, 3- and 4-byte sequences; length is in bytes", blob(0x91, uni.encode()), S(uni)),
    case("embedded_nul", "String containing U+0000", blob(0x91, b"a\x00b"), S("a\u0000b")),
]

decs = [
    ("zero", "0", "Zero"),
    ("one", "1", "Integer value"),
    ("one_point_five", "1.5", "Simple fraction"),
    ("negative", "-3.14159", "Negative fraction"),
    ("small", "0.001", "Leading zero before the decimal point"),
    ("large", "1000000", "Integer with trailing zeros (no exponent)"),
    ("high_precision", "1234567890123456789.012345678", "28 significant digits"),
]
suites["decimal"] = [case(n, d, blob(0x92, s.encode()), DEC(s)) for n, s, d in decs]

uuids = [
    ("spec_example", "550e8400-e29b-41d4-a716-446655440000", "Spec §5.10 example: RFC 4122 byte order"),
    ("nil", "00000000-0000-0000-0000-000000000000", "Nil UUID"),
    ("max", "ffffffff-ffff-ffff-ffff-ffffffffffff", "Max UUID"),
    ("byte_order", "00112233-4455-6677-8899-aabbccddeeff", "Distinct bytes; catches mixed-endian (.NET Guid) layouts"),
]
suites["uuid"] = [case(n, d, blob(0x93, uuid.UUID(s).bytes), UU(s)) for n, s, d in uuids]

suites["array"] = [
    case("empty", "Empty array", arr(), A()),
    case("spec_example", "[true, 42] (spec §5.11 example)", arr(b"\x03", i64(42)), A(B(True), I(42))),
    case("mixed", "Mixed element types", arr(b"\x00", blob(0x91, b"a"), f64(1.5), blob(0x90, b"\x01")),
         A(N, S("a"), F(1.5), BIN(b"\x01"))),
    case("nested", "Nested arrays [[], [null]]", arr(arr(), arr(b"\x00")), A(A(), A(N))),
]

k255 = "k" * 255
suites["object"] = [
    case("empty", "Empty object", obj(), O()),
    case("spec_example", '{"x": 1} (spec §5.12 example)', obj(("x", i64(1))), O(x=I(1))),
    case("sentinel_terminated", "Object ended by Sentinel in value position; the dangling key is discarded",
         b"\x80" + key("x") + i64(1) + key("dangling") + b"\xff", O(x=I(1)), canonical=False),
    case("sentinel_terminated_empty", "Object with only a dangling key before the Sentinel is empty",
         b"\x80" + key("dangling") + b"\xff", O(), canonical=False),
    case("max_key_length", "255-byte key: key length 0xFF is a length, not a Sentinel",
         obj((k255, b"\x03")), Od({k255: B(True)})),
    case("key_length_0x90", "144-byte key: key length 0x90 is a length, not a Binary type byte (§4.5)",
         obj(("p" * 144, b"\x02")), Od({"p" * 144: B(False)})),
    case("key_length_0xC0", "192-byte key: key length 0xC0 is a length, not a reserved type byte (§4.5)",
         obj(("r" * 192, b"\x02")), Od({"r" * 192: B(False)})),
    case("key_length_0xFE", "254-byte key: key length 0xFE is a length, not a Document Header (§7.3)",
         obj(("h" * 254, b"\x03")), Od({"h" * 254: B(True)})),
    case("unicode_key", "Key with multi-byte UTF-8 (already NFC)", obj(("caf\u00e9", b"\x00")), Od({"caf\u00e9": N})),
    case("nfd_key_normalized", "Key written in NFD (e + U+0301) decodes as its NFC form (§6.1)",
         obj(("cafe\u0301", b"\x00")), Od({"caf\u00e9": N}), canonical=False),
    case("compatibility_char_not_folded", "NFC is canonical, not compatibility, normalization: U+FB01 (fi ligature) stays",
         obj(("\ufb01", b"\x00")), Od({"\ufb01": N})),
    case("multiple_keys", "Several keys with different value types",
         obj(("a", i64(1)), ("b", blob(0x91, b"two")), ("c", b"\x02")),
         O(a=I(1), b=S("two"), c=B(False)), canonical=False),
]

suites["kvarray"] = [
    case("empty", "Empty Key-Value Array (§5.11.1)", b"\x41\xff", KV()),
    case("spec_example", "{1: \"one\", 2: \"two\"} with Int64 keys (spec §5.11.1 example)",
         kv((i64(1), blob(0x91, b"one")), (i64(2), blob(0x91, b"two"))),
         KV((I(1), S("one")), (I(2), S("two")))),
    case("string_keys", "String keys are values: kept exactly, not normalized (e + U+0301 stays NFD)",
         kv((blob(0x91, "cafe\u0301".encode()), i64(1)), (blob(0x91, b"x" * 300), i64(2))),
         KV((S("cafe\u0301"), I(1)), (S("x" * 300), I(2)))),
    case("mixed_key_types", "Int64 1, String \"1\" and Null are three different keys",
         kv((i64(1), b"\x02"), (blob(0x91, b"1"), b"\x03"), (b"\x00", b"\x00")),
         KV((I(1), B(False)), (S("1"), B(True)), (N, N))),
    case("structured_key", "A key may be an Object or an Array",
         kv((obj(("id", i64(7))), b"\x03"), (arr(i64(1), i64(2)), b"\x02")),
         KV((O(id=I(7)), B(True)), (A(I(1), I(2)), B(False)))),
    case("zero_and_negative_zero", "Float64 0.0 and -0.0 have different bit patterns: distinct keys to a dynamic decoder",
         kv((f64(0.0), i64(1)), (f64(-0.0), i64(2))), KV((F(0.0), I(1)), (F("-0"), I(2)))),
    case("v_before_k", "Pair with v written before k: decoders accept either order",
         b"\x41" + obj(("v", i64(9)), ("k", i64(1))) + b"\xff", KV((I(1), I(9))), canonical=False),
    case("uuid_and_decimal_keys", "UUID and Decimal keys",
         kv((blob(0x93, uuid.UUID("550e8400-e29b-41d4-a716-446655440000").bytes), i64(1)), (blob(0x92, b"1.5"), i64(2))),
         KV((UU("550e8400-e29b-41d4-a716-446655440000"), I(1)), (DEC("1.5"), I(2)))),
]

suites["nested"] = [
    case("object_in_array", 'Array containing an object: [{"id": 7}]', arr(obj(("id", i64(7)))), A(O(id=I(7)))),
    case("array_in_object", '{"tags": ["a", "b"]}', obj(("tags", arr(blob(0x91, b"a"), blob(0x91, b"b")))),
         O(tags=A(S("a"), S("b")))),
    case("deep", "Four levels: {\"a\": [{\"b\": [null]}]}", obj(("a", arr(obj(("b", arr(b"\x00")))))),
         O(a=A(O(b=A(N))))),
    case("max_depth", "64 nested Arrays (the default maximum depth, §7.2) with an Int64 innermost",
         b"\x40" * 64 + i64(1) + b"\xff" * 64, nest(64, I(1))),
    case("record", "A realistic record mixing every type",
         obj(("id", blob(0x93, uuid.UUID("550e8400-e29b-41d4-a716-446655440000").bytes)),
             ("name", blob(0x91, b"Ada")),
             ("active", b"\x03"),
             ("count", i64(3)),
             ("big", u64(2**64 - 1)),
             ("ratio", f64(0.25)),
             ("price", blob(0x92, b"19.99")),
             ("created", f64(1700000000000.0, 0x09)),
             ("avatar", blob(0x90, b"\x89PNG")),
             ("parent", b"\x00"),
             ("children", arr(obj(("name", blob(0x91, b"Bo")))))),
         O(id=UU("550e8400-e29b-41d4-a716-446655440000"), name=S("Ada"), active=B(True), count=I(3),
           big=U(2**64 - 1), ratio=F(0.25), price=DEC("19.99"), created=D(1700000000000),
           avatar=BIN(b"\x89PNG"), parent=N, children=A(O(name=S("Bo")))),
         canonical=False),
]

suites["forward_compat"] = [
    case("unknown_null_range", "0x01 rounds down to Null", b"\x01", N, canonical=False),
    case("unknown_int64_range", "0x06 rounds down to Int64", bytes([0x06]) + struct.pack("<q", 42), I(42), canonical=False),
    case("unknown_int64_range_top", "0x07 rounds down to Int64", bytes([0x07]) + struct.pack("<q", -5), I(-5), canonical=False),
    case("unknown_float64_range", "0x0A rounds down to Float64, not DateTime", f64(1.5, 0x0A), F(1.5), canonical=False),
    case("unknown_float64_range_top", "0x0F rounds down to Float64", f64(-2.0, 0x0F), F(-2.0), canonical=False),
    case("unknown_binary_range", "0x95 rounds down to Binary, not Vector", blob(0x95, b"\x01\x02"), BIN(b"\x01\x02"), canonical=False),
    case("unknown_binary_range_top", "0xAF rounds down to Binary", blob(0xAF, b"xyz"), BIN(b"xyz"), canonical=False),
    case("unknown_fixed_binary_range", "0x14 rounds down to fixed-length Binary (§5.7.1)", blob(0x14, b"\x01\x02"), BIN(b"\x01\x02"), canonical=False),
    case("unknown_fixed_binary_range_top", "0x3F rounds down to fixed-length Binary (§5.7.1)", blob(0x3F, b"xyz"), BIN(b"xyz"), canonical=False),
    case("unknown_array_range", "0x42 (first unassigned Array subtype) rounds down to Array", arr(b"\x03", ty=0x42), A(B(True)), canonical=False),
    case("unknown_array_range_top", "0x7F rounds down to Array", arr(ty=0x7F), A(), canonical=False),
    case("unknown_object_range", "0x81 rounds down to Object", obj(("x", i64(1)), ty=0x81), O(x=I(1)), canonical=False),
    case("unknown_object_range_top", "0x8F rounds down to Object", obj(ty=0x8F), O(), canonical=False),
    case("unknown_nested", "Unknown type bytes inside a container are rounded down too",
         arr(f64(2.5, 0x0B), obj(("k", blob(0xA0, b"\xAA"))), b"\x01"),
         A(F(2.5), O(k=BIN(b"\xAA")), N), canonical=False),
]

# Legacy fixed-length Binary family (§5.7.1): decodes like the 0x90 series; a target-0.3 encoder
# writes these exact bytes.
L = dict(target="0.3")
suites["legacy"] = [
    case("binary_deadbeef", "Fixed-length Binary DE AD BE EF (spec §5.7.1 example)", blob(0x10, bytes.fromhex("DEADBEEF")), BIN(bytes.fromhex("DEADBEEF")), **L),
    case("binary_empty", "Fixed-length empty Binary", blob(0x10, b""), BIN(b""), **L),
    case("string_hello", "Fixed-length String", blob(0x11, b"hello"), S("hello"), **L),
    case("string_unicode", "Fixed-length String with multi-byte UTF-8", blob(0x11, "h\u00e9llo \u4e16\u754c \U0001F600".encode()), S("h\u00e9llo \u4e16\u754c \U0001F600"), **L),
    case("decimal", "Fixed-length Decimal", blob(0x12, b"-3.14159"), DEC("-3.14159"), **L),
    case("uuid", "Fixed-length UUID (length 16 as 8 bytes)", blob(0x13, uuid.UUID("550e8400-e29b-41d4-a716-446655440000").bytes), UU("550e8400-e29b-41d4-a716-446655440000"), **L),
    case("record", "A 0.3-era record: Object with fixed-length String, UUID, Binary and a Key-Value Array",
         obj(("id", blob(0x13, uuid.UUID("550e8400-e29b-41d4-a716-446655440000").bytes)), ("name", blob(0x11, b"Ada")), ("avatar", blob(0x10, b"\x89PNG")),
             ("scores", kv((blob(0x11, b"math"), i64(90))))),
         O(id=UU("550e8400-e29b-41d4-a716-446655440000"), name=S("Ada"), avatar=BIN(b"\x89PNG"), scores=KV((S("math"), I(90)))),
         canonical=False),
    case("mixed_forms", "Fixed-length and varuint forms in one Array decode identically",
         arr(blob(0x11, b"a"), blob(0x91, b"a"), blob(0x10, b"\x01"), blob(0x90, b"\x01")),
         A(S("a"), S("a"), BIN(b"\x01"), BIN(b"\x01")), canonical=False),
]

# Document Header (§7.3): 0xFE [revision varuint], only before the root value.
suites["header"] = [
    case("rev1_int64", "Header (revision 1) before an Int64", header() + i64(42), I(42), header=True),
    case("rev1_null", "Header before Null: the smallest document with a header", header() + b"\x00", N, header=True),
    case("rev1_string", "Header before a String", header() + blob(0x91, b"hello"), S("hello"), header=True),
    case("rev1_object", "Header before an Object", header() + obj(("x", i64(1))), O(x=I(1)), header=True),
    case("rev1_legacy_value", "Header before a fixed-length String: decoders accept any mix", header() + blob(0x11, b"hi"), S("hi"), canonical=False),
    case("rev0_accepted", "Revision 0 is not an error: decoding is best effort", header(0) + i64(1), I(1), canonical=False),
    case("rev2_accepted", "Unknown revision 2 is not an error", header(2) + i64(1), I(1), canonical=False),
    case("rev128_accepted", "Revision 128 (2-byte varuint 80 01) is not an error", header(128) + i64(1), I(1), canonical=False),
    case("rev_non_minimal", "Revision 1 padded to 2 bytes (81 00)", b"\xFE\x81\x00\x00", error=True),
    case("rev_truncated", "Header whose varuint ends with the continuation bit set", b"\xFE\x80", error=True),
    case("marker_only", "0xFE with nothing after it", b"\xFE", error=True),
    case("no_root_value", "Header with no root value after it", header(), error=True),
    case("header_twice", "Two headers in a row: 0xFE is only valid once, before the root value", header() + header() + b"\x00", error=True),
    case("in_array", "0xFE as an Array element", b"\x40" + header() + b"\x00\xFF", error=True),
    case("as_object_value", "0xFE as an Object value", b"\x80" + key("x") + header() + b"\x00\x00", error=True),
    case("as_kvarray_value", "0xFE as a Key-Value Array value",
         b"\x41\x80" + key("k") + i64(1) + key("v") + header() + b"\x00\x00\xFF", error=True),
    case("after_root", "Header after the root value", b"\x00" + header(), error=True),
]

suites["invalid"] = [
    case("empty_input", "No bytes at all", b"", error=True),
    case("reserved_B0", "Reserved type byte 0xB0 at the root (§4.5)", b"\xB0", error=True),
    case("reserved_C0_object_layout", "0xC0 followed by an empty-object terminator: reserved, not rounded down to Object (§4.5)", b"\xC0\x00", error=True),
    case("reserved_DF", "Reserved type byte 0xDF at the root (§4.5)", b"\xDF\x00", error=True),
    case("reserved_F0", "Reserved type byte 0xF0 at the root (§4.5)", b"\xF0", error=True),
    case("reserved_FD", "Reserved type byte 0xFD at the root (§4.5)", b"\xFD\x00", error=True),
    case("vector_element_type_E0", "Vector element type 0xE0 as a standalone value (§4.5)", b"\xE0\x00", error=True),
    case("vector_element_type_EF", "Vector element type 0xEF as a standalone value (§4.5)", b"\xEF\x00", error=True),
    case("reserved_in_array", "Reserved type byte as an Array element (§4.5)", b"\x40\x03\xB0\xFF", error=True),
    case("reserved_object_value", "Reserved type byte as an Object value (§4.5)", b"\x80" + key("x") + b"\xC0\x00", error=True),
    case("reserved_kvarray_key", "Vector element type as a Key-Value Array key (§4.5)", b"\x41\x80" + key("k") + b"\xE5", error=True),
    case("legacy_truncated_length", "Fixed-length Binary with a 3-byte length field", b"\x10\x01\x00\x00", error=True),
    case("legacy_truncated_payload", "Fixed-length Binary claiming 4 bytes with only 2 present", b"\x10" + struct.pack("<Q", 4) + b"\xDE\xAD", error=True),
    case("legacy_huge_length", "Fixed-length Binary claiming 2^63 bytes", b"\x10" + struct.pack("<Q", 2**63), error=True),
    case("legacy_uuid_short", "Fixed-length UUID with length 15", blob(0x13, b"\x00" * 15), error=True),
    case("legacy_invalid_utf8", "Fixed-length String with invalid UTF-8", blob(0x11, b"a\xffb"), error=True),
    case("sentinel_root", "Sentinel is not a value (§5.13)", b"\xff", error=True),
    case("unterminated_array", "Array with an element and no Sentinel", b"\x40\x03", error=True),
    case("truncated_int64", "Int64 with only 4 payload bytes", b"\x04\x01\x02\x03\x04", error=True),
    case("truncated_float64", "Float64 with only 7 payload bytes", b"\x08" + b"\x00" * 7, error=True),
    case("truncated_length", "Binary whose varuint length ends with the continuation bit set", b"\x90\x80", error=True),
    case("truncated_length_multi", "Binary whose 3-byte varuint length stops after 2 bytes", b"\x90\x80\x80", error=True),
    case("truncated_payload", "Binary claiming 4 bytes with only 2 present", b"\x90" + uleb(4) + b"\xDE\xAD", error=True),
    case("huge_length", "Binary claiming 2^63 bytes", b"\x90" + uleb(2**63), error=True),
    case("max_length", "Binary claiming 2^64-1 bytes (longest valid varuint)", b"\x90" + uleb(2**64 - 1), error=True),
    case("varuint_non_minimal", "Length 5 padded to 2 bytes (85 00) (§3.3)", b"\x90\x85\x00" + b"\x00" * 5, error=True),
    case("varuint_non_minimal_zero", "Length 0 padded to 2 bytes (80 00) (§3.3)", b"\x90\x80\x00", error=True),
    case("varuint_non_minimal_long", "Length 1 padded to 10 bytes (§3.3)", b"\x90" + b"\x81" + b"\x80" * 8 + b"\x00" + b"\x00", error=True),
    case("varuint_overflow_10th_byte", "10-byte varuint whose last byte is 02: value above 2^64-1 (§3.3)", b"\x90" + b"\xFF" * 9 + b"\x02", error=True),
    case("varuint_too_long", "11-byte varuint (§3.3)", b"\x90" + b"\x80" * 10 + b"\x01", error=True),
    case("varuint_non_minimal_string", "String \"hi\" with length padded to 2 bytes (82 00)", b"\x91\x82\x00hi", error=True),
    case("uuid_non_minimal_length", "UUID with length 16 padded to 2 bytes (90 00)", b"\x93\x90\x00" + b"\x00" * 16, error=True),
    case("invalid_utf8_string", "String with an invalid UTF-8 byte (0xFF)", blob(0x91, b"a\xffb"), error=True),
    case("invalid_utf8_overlong", "String with an overlong encoding of '/' (C0 AF)", blob(0x91, b"\xc0\xaf"), error=True),
    case("invalid_utf8_surrogate", "String with an encoded UTF-16 surrogate (ED A0 80)", blob(0x91, b"\xed\xa0\x80"), error=True),
    case("invalid_utf8_key", "Object key with invalid UTF-8", b"\x80\x01\xff\x00\x00", error=True),
    case("uuid_short", "UUID with length 15", blob(0x93, b"\x00" * 15), error=True),
    case("uuid_long", "UUID with length 17", blob(0x93, b"\x00" * 17), error=True),
    case("truncated_object_key", "Object key length 5 with only 2 key bytes", b"\x80\x05ab", error=True),
    case("unterminated_object", "Object with a key-value pair and no terminator", b"\x80" + key("x") + b"\x00", error=True),
    case("truncated_nested", "Array ending inside a nested object", b"\x40\x80" + key("x"), error=True),
    case("length_near_int32_max", "Binary claiming 2^31-1 bytes with none present (guards against `pos + len` overflow)",
         b"\x90" + uleb(2**31 - 1), error=True),
    case("trailing_bytes", "A complete Null root followed by an extra byte (§7)", b"\x00\x00", error=True),
    case("invalid_decimal", "Decimal payload that is not a number (§5.9)", blob(0x92, b"abc"), error=True),
    case("invalid_decimal_exponent", "Decimal payload in exponent notation (§5.9)", blob(0x92, b"1e5"), error=True),
    case("invalid_decimal_empty", "Decimal with an empty payload (§5.9)", blob(0x92, b""), error=True),
    case("invalid_decimal_no_fraction_digits", "Decimal with a '.' and no digits after it (§5.9)", blob(0x92, b"1."), error=True),
    case("deep_nesting", "65 nested Arrays: exceeds the default maximum depth of 64 (§7.2)",
         b"\x40" * 65 + b"\xff" * 65, error=True),
    case("deep_nesting_object", "64 nested Arrays around an Object: the Object is at depth 65 (§7.2)",
         b"\x40" * 64 + obj() + b"\xff" * 64, error=True),
    case("kvarray_element_not_object", "Key-Value Array element that isn't an Object (§5.11.1)",
         b"\x41" + i64(1) + b"\xff", error=True),
    case("kvarray_missing_v", "Pair Object without v", b"\x41" + obj(("k", i64(1))) + b"\xff", error=True),
    case("kvarray_missing_k", "Pair Object without k", b"\x41" + obj(("v", i64(1))) + b"\xff", error=True),
    case("kvarray_extra_key", "Pair Object with a key other than k and v",
         b"\x41" + obj(("k", i64(1)), ("v", i64(2)), ("x", i64(3))) + b"\xff", error=True),
    case("kvarray_duplicate_int_keys", "Two pairs with Int64 key 1",
         kv((i64(1), i64(1)), (i64(1), i64(2))), error=True),
    case("kvarray_duplicate_string_keys", "Two pairs with String key \"a\"",
         kv((blob(0x91, b"a"), i64(1)), (blob(0x91, b"a"), i64(2))), error=True),
    case("kvarray_duplicate_object_keys", "Two pairs whose keys are equal Objects",
         kv((obj(("id", i64(7))), i64(1)), (obj(("id", i64(7))), i64(2))), error=True),
    case("kvarray_duplicate_nfc_object_keys", "Object keys inside a key compare after NFC: {\u00e9: 1} and {e + U+0301: 1} are equal",
         kv((obj(("\u00e9", i64(1))), i64(1)), (obj(("e\u0301", i64(1))), i64(2))), error=True),
    case("kvarray_depth", "63 nested Arrays around a Key-Value Array: its pair Object is at depth 65 (§7.2)",
         b"\x40" * 63 + kv((i64(1), i64(2))) + b"\xff" * 63, error=True),
    case("nfc_key_collision", "Keys \u00e9 (NFC) and e + U+0301 (NFD) are the same key after normalization (§6.1)",
         obj(("\u00e9", i64(1)), ("e\u0301", i64(2))), error=True),
    case("nfc_key_collision_reversed", "The NFD form first, then the NFC form (§6.1)",
         obj(("e\u0301", i64(1)), ("\u00e9", i64(2))), error=True),
    case("nfc_key_collision_singleton", "U+212A KELVIN SIGN normalizes to ASCII K (§6.1)",
         obj(("K", i64(1)), ("\u212a", i64(2))), error=True),
]

OUT.mkdir(parents=True, exist_ok=True)
names = {
    "null": "Null", "boolean": "Boolean", "int64": "Int64", "uint64": "UInt64", "float64": "Float64",
    "datetime": "DateTime", "binary": "Binary", "string": "String", "decimal": "Decimal", "uuid": "UUID",
    "array": "Array", "kvarray": "Key-Value Array", "object": "Object", "nested": "Nested", "forward_compat": "Forward Compatibility",
    "legacy": "Legacy Fixed-Length Binary", "header": "Document Header", "invalid": "Invalid Input",
}
for fname, cases in suites.items():
    names_seen = [c["name"] for c in cases]
    assert len(names_seen) == len(set(names_seen)), fname
    doc = {"suite": names[fname], "cases": cases}
    (OUT / f"{fname}.json").write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
print(sum(len(c) for c in suites.values()), "cases in", len(suites), "files")
