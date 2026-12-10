"""
Unsigned LEB128 ("varuint") length fields, spec §3.3.

The varuint Binary family (0x90–0xAF: Binary, String, Decimal, UUID and
unknown subtypes) prefixes its payload with a varuint byte length, and the
Document Header (0xFE) carries its revision as one. 7 bits per byte, least
significant group first, high bit (0x80) set on every byte but the last.
The legacy 0x10–0x3F family uses a fixed 8-byte length instead (§5.7.1).
"""
from __future__ import annotations

from typing import Callable

from ._types import SnowedDecodeError, SnowedEncodeError

_MAX_UINT64 = (1 << 64) - 1
_MAX_BYTES = 10


def encode_varuint(value: int) -> bytes:
    """Return the minimal varuint encoding of *value* (0 ≤ value < 2⁶⁴)."""
    if value < 0 or value > _MAX_UINT64:
        raise SnowedEncodeError(
            f"varuint value {value} is outside the unsigned 64-bit range"
        )
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def read_varuint(read_byte: Callable[[], int]) -> int:
    """Read one varuint, calling *read_byte* once per byte.

    Reads exactly the bytes of the varuint and no more. *read_byte* must
    raise :exc:`SnowedDecodeError` at end of input, which covers the
    truncation case. Raises :exc:`SnowedDecodeError` on a non-minimal
    encoding (a final ``0x00`` after other bytes) or a value above 2⁶⁴ − 1.
    """
    result = 0
    for index in range(_MAX_BYTES):
        byte = read_byte()
        if index == _MAX_BYTES - 1 and byte > 0x01:
            raise SnowedDecodeError(
                "varuint overflow: 10th byte must be 0x00 or 0x01, "
                f"got 0x{byte:02x}"
            )
        result |= (byte & 0x7F) << (7 * index)
        if not byte & 0x80:
            if byte == 0 and index > 0:
                raise SnowedDecodeError(
                    "Non-minimal varuint: encoding ends with a 0x00 byte"
                )
            return result
    # Unreachable: the 10th byte is ≤ 0x01, so its continuation bit is clear.
    raise SnowedDecodeError("varuint overflow: longer than 10 bytes")
