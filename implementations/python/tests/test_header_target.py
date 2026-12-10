"""
Spec 0.4 format revision: the two Binary-family forms (§5.7, §5.7.1),
reserved and Vector element type bytes (§4.5), the Document Header (§7.3)
and encoding targets (§7.4).
"""
from __future__ import annotations

import decimal
import io
import struct
import uuid
from dataclasses import dataclass, field
from typing import Optional

import pytest

import snowed
from snowed import SnowedDecodeError, SnowedEncodeError, SnowedValue, Target
from snowed._writer import SnowedWriter


def wire(hex_str: str) -> bytes:
    return bytes.fromhex(hex_str)


def fixed(type_byte: int, payload: bytes) -> bytes:
    """A fixed-length (0x10-series) Binary-family value."""
    return bytes([type_byte]) + struct.pack("<Q", len(payload)) + payload


def varlen(type_byte: int, payload: bytes) -> bytes:
    """A varuint (0x90-series) Binary-family value, payload < 128 bytes."""
    assert len(payload) < 128
    return bytes([type_byte, len(payload)]) + payload


U = uuid.UUID("550e8400-e29b-41d4-a716-446655440000")
INT_1 = wire("04 01 00 00 00 00 00 00 00")

# (fixed byte, payload, loads() result, loads_value() result)
FORMS = [
    (0x10, b"\xde\xad", b"\xde\xad", SnowedValue.Binary(b"\xde\xad")),
    (0x11, b"hi", "hi", SnowedValue.Str("hi")),
    (0x12, b"-1.5", decimal.Decimal("-1.5"), SnowedValue.Decimal("-1.5")),
    (0x13, U.bytes, U, SnowedValue.Uuid(U.bytes)),
    (0x14, b"xy", b"xy", SnowedValue.Binary(b"xy")),   # unknown → Binary
    (0x2F, b"xy", b"xy", SnowedValue.Binary(b"xy")),   # and 0xAF
]

RESERVED = [0xB0, 0xC0, 0xDF, 0xE0, 0xE5, 0xEF, 0xF0, 0xFD]
NOT_VALUES = RESERVED + [0xFE]


# ── Both Binary-family forms decode identically ──────────────────────────────

class TestBothForms:

    @pytest.mark.parametrize("fixed_byte, payload, native, value", FORMS)
    def test_decode_identically(self, fixed_byte, payload, native, value):
        for data in (fixed(fixed_byte, payload), varlen(fixed_byte + 0x80, payload)):
            assert snowed.loads(data) == native
            assert snowed.loads_value(data) == value
            assert snowed.load(io.BytesIO(data)) == native

    def test_vector_byte_is_binary_for_now(self):
        # 0x94 (Vector) is draft and not implemented: it rounds down to Binary.
        data = wire("94 03 08 00 00")
        assert snowed.loads(data) == b"\x08\x00\x00"
        assert snowed.loads_value(data) == SnowedValue.Binary(b"\x08\x00\x00")
        assert snowed.loads(wire("AF 01 7A")) == b"z"

    def test_mixed_in_one_document(self):
        data = (
            wire("40")
            + fixed(0x11, b"a") + varlen(0x91, b"b")
            + fixed(0x13, U.bytes) + varlen(0x93, U.bytes)
            + wire("80 01 78") + fixed(0x12, b"1") + wire("01 79") + varlen(0x92, b"2") + wire("00")
            + wire("FF")
        )
        assert snowed.loads(data) == [
            "a", "b", U, U, {"x": decimal.Decimal(1), "y": decimal.Decimal(2)}
        ]
        assert list(snowed.loads_value(data).elements[:2]) == [
            SnowedValue.Str("a"), SnowedValue.Str("b")
        ]

    @pytest.mark.parametrize("form", ["fixed", "varuint"])
    def test_typed_decoding(self, form):
        @dataclass
        class Rec:
            name: str = ""
            blob: bytes = b""
            amount: Optional[decimal.Decimal] = None
            id: Optional[uuid.UUID] = None

        make = fixed if form == "fixed" else (lambda t, p: varlen(t + 0x80, p))
        data = (
            wire("80")
            + b"\x04name" + make(0x11, b"Ann")
            + b"\x04blob" + make(0x10, b"\x00\x01")
            + b"\x06amount" + make(0x12, b"2.5")
            + b"\x02id" + make(0x13, U.bytes)
            + wire("00")
        )
        assert snowed.loads_dataclass(data, Rec) == Rec(
            "Ann", b"\x00\x01", decimal.Decimal("2.5"), U
        )

    @pytest.mark.parametrize("data", [
        fixed(0x11, b"\xff"),                      # invalid UTF-8
        fixed(0x12, b"1e5"),                       # not plain decimal
        fixed(0x13, U.bytes[:15]),                 # UUID must be 16 bytes
        fixed(0x13, U.bytes + b"\x00"),
        wire("10 05 00 00 00 00 00 00 00 01 02"),  # length past end of input
        wire("10 01 00 00"),                       # truncated length
        wire("10 FF FF FF FF FF FF FF FF"),        # 2^64 - 1
    ])
    def test_fixed_form_validated(self, data):
        for decode in (snowed.loads, snowed.loads_value):
            with pytest.raises(SnowedDecodeError):
                decode(data)

    def test_object_range_is_0x80_to_0x8f(self):
        assert snowed.loads(wire("8F 01 78") + INT_1 + wire("00")) == {"x": 1}
        # 0x90 is Binary now, not an Object.
        assert snowed.loads(wire("90 00")) == b""


# ── Reserved and Vector element type bytes (§4.5) ────────────────────────────

def _record_with_field(value: bytes, name: bytes = b"zz") -> bytes:
    return wire("80") + bytes([len(name)]) + name + value + wire("00")


@dataclass
class _Rec:
    a: int = 0


_DECODERS = [
    snowed.loads,
    snowed.loads_value,
    lambda d: snowed.load(io.BytesIO(d)),
]


class TestNotValueBytes:

    @pytest.mark.parametrize("b", NOT_VALUES)
    @pytest.mark.parametrize("decode", _DECODERS)
    def test_root(self, decode, b):
        with pytest.raises(SnowedDecodeError):
            decode(bytes([b]) + b"\xff" * 16)

    @pytest.mark.parametrize("b", NOT_VALUES)
    @pytest.mark.parametrize("decode", _DECODERS)
    def test_nested(self, decode, b):
        cases = [
            wire("40") + bytes([b]) + wire("FF"),                       # Array element
            wire("40 00") + bytes([b]) + wire("FF"),
            _record_with_field(bytes([b]) + b"\x00"),                   # Object value
            wire("41 80 01 6B") + bytes([b]) + wire("01 76 00 00 FF"),  # KV key
            wire("41 80 01 6B 00 01 76") + bytes([b]) + wire("00 FF"),  # KV value
            wire("41") + bytes([b]) + wire("FF"),                       # KV element
        ]
        for data in cases:
            with pytest.raises(SnowedDecodeError):
                decode(data)

    @pytest.mark.parametrize("b", NOT_VALUES)
    def test_typed_decoder_skipping_unknown_field(self, b):
        # "zz" is not a field of _Rec, but its value can't be skipped.
        data = _record_with_field(bytes([b]) + b"\x00")
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(data, _Rec)
        # Same in a known field, and as the root.
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(_record_with_field(bytes([b]), b"a"), _Rec)
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(bytes([b]), _Rec)

    @pytest.mark.parametrize("b", RESERVED)
    def test_after_header(self, b):
        with pytest.raises(SnowedDecodeError):
            snowed.loads(wire("FE 01") + bytes([b]))

    @pytest.mark.parametrize("length", [0x90, 0xC0, 0xE0, 0xFE, 0xFF])
    def test_key_length_position_unaffected(self, length):
        key = "k" * length
        data = wire("80") + bytes([length]) + key.encode() + INT_1 + wire("00")
        assert snowed.loads(data) == {key: 1}
        assert snowed.loads_value(data) == SnowedValue.Object({key: SnowedValue.Int64(1)})
        assert snowed.load(io.BytesIO(data)) == {key: 1}
        assert snowed.loads_dataclass(data, _Rec) == _Rec()


# ── Document Header: decoding (§7.3) ─────────────────────────────────────────

class TestHeaderDecode:

    @pytest.mark.parametrize("revision, hex_str", [
        (0, "00"), (1, "01"), (2, "02"), (127, "7F"), (128, "80 01"),
        (2**64 - 1, "FF FF FF FF FF FF FF FF FF 01"),
    ])
    def test_any_revision_accepted(self, revision, hex_str):
        data = wire("FE " + hex_str) + INT_1
        assert snowed.loads(data) == 1
        assert snowed.loads_value(data) == SnowedValue.Int64(1)
        assert snowed.load(io.BytesIO(data)) == 1
        assert snowed.header_revision(data) == revision

    def test_header_before_dataclass(self):
        data = wire("FE 02") + _record_with_field(INT_1, b"a")
        assert snowed.loads_dataclass(data, _Rec) == _Rec(1)

    def test_header_revision_none_without_header(self):
        assert snowed.header_revision(INT_1) is None
        assert snowed.header_revision(b"") is None
        assert snowed.header_revision(snowed.dumps(1, header=False)) is None
        assert snowed.header_revision(snowed.dumps(1, target="0.3")) is None

    @pytest.mark.parametrize("hex_str", ["FE 80 00", "FE 80", "FE 85 00 00"])
    def test_header_revision_malformed(self, hex_str):
        with pytest.raises(SnowedDecodeError):
            snowed.header_revision(wire(hex_str))

    @pytest.mark.parametrize("hex_str", [
        "FE",                 # no revision
        "FE 01",              # no root value
        "FE 80 01",           # no root value after a 2-byte revision
        "FE 01 FE 01 00",     # second header
        "FE FE 00",           # 0xFE as the revision: truncated varuint
        "40 FE 01 00 FF",     # header inside an Array
        "80 01 78 FE 01 00 00",  # header as an Object value
        "41 80 01 6B FE 01 04 01 00 00 00 00 00 00 00 01 76 00 00 FF",
        "00 FE 01",           # header after the root: trailing bytes
        "FE 01 00 00",        # trailing bytes after a headed root
    ])
    @pytest.mark.parametrize("decode", [
        snowed.loads,
        snowed.loads_value,
        lambda d: snowed.loads_dataclass(d, _Rec),
    ])
    def test_misplaced_or_incomplete_header(self, decode, hex_str):
        with pytest.raises(SnowedDecodeError):
            decode(wire(hex_str))

    @pytest.mark.parametrize("hex_str", ["FE", "FE 01", "FE 01 FE 01 00", "40 FE 01 00 FF"])
    def test_misplaced_or_incomplete_header_stream(self, hex_str):
        with pytest.raises(SnowedDecodeError):
            snowed.load(io.BytesIO(wire(hex_str)))


# ── Encoding targets and the header (§7.4) ───────────────────────────────────

@dataclass
class _Inner:
    data: bytes = b""
    tags: list = field(default_factory=list)


@dataclass
class _Outer:
    name: str = ""
    inner: _Inner = field(default_factory=_Inner)
    id: uuid.UUID = U
    amount: decimal.Decimal = decimal.Decimal("1.5")
    lookup: dict = field(default_factory=dict)


class TestEncode:

    def test_default_is_0_4_with_header(self):
        assert snowed.dumps("hi") == wire("FE 01 91 02 68 69")
        assert snowed.dumps(b"\x01") == wire("FE 01 90 01 01")
        assert snowed.dumps(decimal.Decimal("2.50")) == wire("FE 01 92 03") + b"2.5"
        assert snowed.dumps(U) == wire("FE 01 93 10") + U.bytes
        assert snowed.dumps(None) == wire("FE 01 00")
        assert snowed.header_revision(snowed.dumps([1, 2])) == 1

    def test_explicit_0_4(self):
        for target in (Target.V0_4, "0.4"):
            assert snowed.dumps("hi", target=target) == wire("FE 01 91 02 68 69")

    def test_header_suppressed(self):
        assert snowed.dumps("hi", header=False) == wire("91 02 68 69")
        assert snowed.dumps(None, header=False) == wire("00")
        buf = io.BytesIO()
        snowed.dump("hi", buf, header=False)
        assert buf.getvalue() == wire("91 02 68 69")

    @pytest.mark.parametrize("target", [Target.V0_3, "0.3"])
    @pytest.mark.parametrize("header", [True, False])
    def test_target_0_3(self, target, header):
        def enc(v):
            return snowed.dumps(v, target=target, header=header)

        assert enc("hi") == fixed(0x11, b"hi")
        assert enc(b"\xde\xad") == fixed(0x10, b"\xde\xad")
        assert enc(decimal.Decimal("-1.50")) == fixed(0x12, b"-1.5")
        assert enc(U) == fixed(0x13, U.bytes)
        assert enc(snowed.SnowedUUID(U.bytes)) == fixed(0x13, U.bytes)
        assert enc(snowed.SnowedDecimal("3")) == fixed(0x12, b"3")
        assert enc(SnowedValue.Str("x")) == fixed(0x11, b"x")
        assert enc(SnowedValue.Binary(b"")) == fixed(0x10, b"")
        assert enc(1) == INT_1                 # other types are unchanged
        assert enc({"k": "v"}) == wire("80 01 6B") + fixed(0x11, b"v") + wire("00")
        assert enc({1: "v"}) == (
            wire("41 80 01 6B") + INT_1 + wire("01 76") + fixed(0x11, b"v") + wire("00 FF")
        )

    def test_target_0_3_nested_and_round_trip(self):
        obj = _Outer("n", _Inner(b"\x01", ["t", b"\x02"]), lookup={2: U})
        data = snowed.dumps(obj, target="0.3")
        assert 0xFE not in data[:1]
        # No 0x90-series byte anywhere the 0.4 form would put one.
        assert data != snowed.dumps(obj, header=False)
        assert snowed.loads(data) == snowed.loads(snowed.dumps(obj))
        buf = io.BytesIO()
        snowed.dump(obj, buf, target=Target.V0_3)
        assert buf.getvalue() == data

    def test_targets_decode_to_same_value(self):
        obj = {"a": [b"x", "y", U, decimal.Decimal("0.1")], "b": {3: "z"}}
        assert snowed.loads(snowed.dumps(obj, target="0.3")) == snowed.loads(snowed.dumps(obj))

    @pytest.mark.parametrize("target", ["0.5", "0.2", "1.0", "", "V0_4", "0.4 ", 0.4, 4, None, b"0.4"])
    def test_invalid_target_rejected(self, target):
        with pytest.raises(SnowedEncodeError, match="target"):
            snowed.dumps(1, target=target)
        buf = io.BytesIO()
        with pytest.raises(SnowedEncodeError, match="target"):
            snowed.dump(1, buf, target=target)
        assert buf.getvalue() == b""
        with pytest.raises(SnowedEncodeError, match="target"):
            SnowedWriter(target=target)

    def test_target_enum_values(self):
        assert Target("0.4") is Target.V0_4
        assert Target("0.3") is Target.V0_3
        assert [t.value for t in Target] == ["0.4", "0.3"]


# ── Exactly one header ───────────────────────────────────────────────────────

class TestSingleHeader:

    @pytest.mark.parametrize("obj", [
        _Outer("n", _Inner(b"\xfe\x01", [_Inner(), {"x": [b"y"]}]), lookup={_Inner.__name__: 1}),
        [[[{"a": {1: [snowed.Map({"k": "v"})]}}]]],
        SnowedValue.Array([SnowedValue.Object({"a": SnowedValue.KeyValueArray([
            (SnowedValue.Str("k"), SnowedValue.Array([SnowedValue.Null()]))
        ])})]),
    ])
    def test_header_only_at_root(self, obj):
        bare = snowed.dumps(obj, header=False)
        assert snowed.dumps(obj) == wire("FE 01") + bare
        # The body decodes without a header; the header-prefixed whole too.
        assert snowed.loads_value(bare) == snowed.loads_value(wire("FE 01") + bare)

    def test_writer_header_only_at_start(self):
        w = SnowedWriter()
        w.write_null()
        with pytest.raises(SnowedEncodeError):
            w.write_header()
        w = SnowedWriter()
        w.write_header()
        with pytest.raises(SnowedEncodeError):
            w.write_header()

    def test_writer_header_refused_for_0_3(self):
        with pytest.raises(SnowedEncodeError):
            SnowedWriter(target="0.3").write_header()


# ── Streaming several documents ──────────────────────────────────────────────

class _Trickle(io.RawIOBase):
    """A stream that returns at most one byte per read() call."""

    def __init__(self, data: bytes) -> None:
        self._data = data
        self._pos = 0

    def readable(self) -> bool:
        return True

    def read(self, n: int = -1) -> bytes:
        if self._pos >= len(self._data) or n == 0:
            return b""
        b = self._data[self._pos : self._pos + 1]
        self._pos += 1
        return b


class TestStreaming:

    def test_consecutive_values_each_with_header(self):
        values = [{"a": b"\x00" * 200}, [1, "two"], None, U, "last"]
        buf = io.BytesIO()
        for v in values:
            snowed.dump(v, buf)
        assert buf.getvalue().count(b"\xfe\x01") >= len(values)
        buf.seek(0)
        for v in values:
            assert snowed.load(buf) == v
        assert buf.read() == b""

    def test_load_stops_at_end_of_value(self):
        first = snowed.dumps([1, [2]])
        buf = io.BytesIO(first + b"\xc0rest")
        assert snowed.load(buf) == [1, [2]]
        assert buf.tell() == len(first)
        assert buf.read() == b"\xc0rest"

    def test_mixed_headers_and_targets(self):
        buf = io.BytesIO()
        snowed.dump("a", buf)
        snowed.dump("b", buf, header=False)
        snowed.dump("c", buf, target="0.3")
        buf.write(wire("FE 80 01") + INT_1)   # revision 128
        buf.write(wire("FE 00 00"))            # revision 0, Null
        buf.seek(0)
        assert [snowed.load(buf) for _ in range(5)] == ["a", "b", "c", 1, None]
        with pytest.raises(SnowedDecodeError):
            snowed.load(buf)                    # end of stream

    def test_short_reads(self):
        values = ["x" * 300, {"k": b"\x01\x02"}, [U, decimal.Decimal("9.9")]]
        data = b"".join(snowed.dumps(v) for v in values)
        stream = _Trickle(data)
        assert [snowed.load(stream) for _ in values] == values

    def test_truncated_stream(self):
        data = snowed.dumps(b"\x00" * 50)
        with pytest.raises(SnowedDecodeError):
            snowed.load(io.BytesIO(data[:-1]))
        with pytest.raises(SnowedDecodeError):
            snowed.load(_Trickle(data[:-1]))

    def test_huge_length_does_not_preallocate(self):
        # A length of 2^62 with no payload must fail fast, not allocate.
        data = wire("90 80 80 80 80 80 80 80 80 40")
        with pytest.raises(SnowedDecodeError):
            snowed.load(io.BytesIO(data))
        with pytest.raises(SnowedDecodeError):
            snowed.load(io.BytesIO(wire("10 00 00 00 00 00 00 00 40")))
