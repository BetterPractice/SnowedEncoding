"""Tests for the varuint (unsigned LEB128) length field, spec §3.3, used by the
0x90–0xAF Binary family and the Document Header revision."""
from __future__ import annotations

import io

import pytest

import snowed
from snowed import SnowedDecodeError, SnowedEncodeError
from snowed._reader import SnowedReader
from snowed._varuint import encode_varuint


def wire(hex_str: str) -> bytes:
    return bytes.fromhex(hex_str.replace(" ", ""))


def decode_varuint(data: bytes) -> tuple[int, int]:
    """Decode one varuint; return (value, bytes consumed)."""
    reader = SnowedReader(data)
    value = reader.read_varuint()
    return value, len(data) - reader.remaining


BOUNDARIES = [
    (0, "00"),
    (1, "01"),
    (5, "05"),
    (127, "7F"),
    (128, "80 01"),
    (200, "C8 01"),
    (300, "AC 02"),
    (16383, "FF 7F"),
    (16384, "80 80 01"),
    (2**21 - 1, "FF FF 7F"),
    (2**21, "80 80 80 01"),
    (2**63, "80 80 80 80 80 80 80 80 80 01"),
    (2**64 - 1, "FF FF FF FF FF FF FF FF FF 01"),
]


@pytest.mark.parametrize("value, hex_str", BOUNDARIES)
def test_encode(value, hex_str):
    assert encode_varuint(value) == wire(hex_str)


@pytest.mark.parametrize("value, hex_str", BOUNDARIES)
def test_decode(value, hex_str):
    assert decode_varuint(wire(hex_str)) == (value, len(wire(hex_str)))


def test_decode_stops_at_last_byte():
    # Bytes after the varuint are not consumed.
    reader = SnowedReader(wire("80 01 AA BB"))
    assert reader.read_varuint() == 128
    assert reader.remaining == 2


@pytest.mark.parametrize("value", [-1, 2**64])
def test_encode_out_of_range(value):
    with pytest.raises(SnowedEncodeError):
        encode_varuint(value)


@pytest.mark.parametrize("hex_str", [
    "80 00",                            # 0, padded
    "85 00",                            # 5, padded
    "FF 00",                            # 127, padded
    "80 81 00",                         # 128, padded
    "FF FF FF FF FF FF FF FF FF 00",    # 2^63 - 1 padded to 10 bytes
])
def test_reject_non_minimal(hex_str):
    with pytest.raises(SnowedDecodeError, match="[Nn]on-minimal"):
        decode_varuint(wire(hex_str))


@pytest.mark.parametrize("hex_str", [
    "FF FF FF FF FF FF FF FF FF 02",     # 2^64: 10th byte > 0x01
    "FF FF FF FF FF FF FF FF FF 7F",
    "80 80 80 80 80 80 80 80 80 81 01",  # 11 bytes
    "FF FF FF FF FF FF FF FF FF FF FF 01",
])
def test_reject_overflow(hex_str):
    with pytest.raises(SnowedDecodeError, match="overflow"):
        decode_varuint(wire(hex_str))


@pytest.mark.parametrize("hex_str", ["", "80", "FF FF", "80 80 80 80 80 80 80 80 80"])
def test_reject_truncated(hex_str):
    with pytest.raises(SnowedDecodeError, match="end of input"):
        decode_varuint(wire(hex_str))


# ── Through the public API ────────────────────────────────────────────────────

@pytest.mark.parametrize("size, prefix", [(0, "00"), (127, "7F"), (128, "80 01"),
                                          (16383, "FF 7F"), (16384, "80 80 01")])
def test_binary_length_prefix(size, prefix):
    payload = b"\xab" * size
    data = snowed.dumps(payload, header=False)
    assert data == wire("90 " + prefix) + payload
    assert snowed.loads(data) == payload
    assert snowed.load(io.BytesIO(data)) == payload


def test_string_length_is_utf8_bytes():
    data = snowed.dumps("é" * 100, header=False)  # 200 UTF-8 bytes
    assert data[:3] == wire("91 C8 01")


@pytest.mark.parametrize("hex_str", [
    "90 85 00 01 02 03 04 05",   # non-minimal length
    "91 80 00",                  # non-minimal zero length
    "90 80",                     # truncated length
    "90 FF FF FF FF FF FF FF FF FF 02",  # overflow
    "90 FF FF FF FF FF FF FF FF FF 01",  # 2^64 - 1: longer than the input
    "90 05 01 02",               # length exceeds remaining input
    "95 85 00 01 02 03 04 05",   # unknown varuint subtype: same rules
    "FE 85 00 00",               # non-minimal header revision
    "FE 80",                     # truncated header revision
])
def test_bad_length_rejected(hex_str):
    for decode in (snowed.loads, snowed.loads_value):
        with pytest.raises(SnowedDecodeError):
            decode(wire(hex_str))


def test_uuid_padded_length_rejected():
    raw = bytes(range(16))
    assert snowed.loads(wire("93 10") + raw) is not None
    for decode in (snowed.loads, snowed.loads_value):
        with pytest.raises(SnowedDecodeError):
            decode(wire("93 90 00") + raw)
        with pytest.raises(SnowedDecodeError):
            decode(wire("93 0F") + raw[:15])
