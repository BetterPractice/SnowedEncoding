"""
Type indicator byte classification (spec §4.2–§4.5, §7.3).

Every byte a decoder reads where a value is expected goes through
:func:`base_type`. Bytes below 0xB0 round down to their base type (§4.4);
reserved bytes, Vector element types (0xE0–0xEF) and the Document Header
marker (0xFE) are decode errors there, never rounded down (§4.5).
"""
from __future__ import annotations

from ._types import SnowedDecodeError

NULL = 0x00
BOOL_FALSE = 0x02
BOOL_TRUE = 0x03
INT64 = 0x04
UINT64 = 0x05
FLOAT64 = 0x08
DATETIME = 0x09

# Binary family, fixed 8-byte LE length (legacy, §5.7.1). Subtypes 0x11–0x13.
BINARY_FIXED = 0x10
STRING_FIXED = 0x11
DECIMAL_FIXED = 0x12
UUID_FIXED = 0x13

ARRAY = 0x40
KEY_VALUE_ARRAY = 0x41
OBJECT = 0x80

# Binary family, minimal varuint length (§5.7). Each byte is its fixed-length
# counterpart plus 0x80.
BINARY = 0x90
STRING = 0x91
DECIMAL = 0x92
UUID = 0x93

HEADER = 0xFE
SENTINEL = 0xFF

# The revision this implementation writes in a Document Header (§7.3).
HEADER_REVISION = 1


def base_type(b: int) -> int:
    """Return the base type whose layout parses type byte *b* (§4.3, §4.4).

    The result is one of 0x00 (Null), 0x04 (Int64, including the Booleans
    0x02/0x03), 0x08 (Float64), 0x10 (fixed-length Binary), 0x40 (Array),
    0x80 (Object), 0x90 (varuint Binary) or 0xFF (Sentinel).

    Raises :exc:`SnowedDecodeError` for bytes that belong to no base type:
    reserved (0xB0–0xDF, 0xF0–0xFD), Vector element types (0xE0–0xEF) and
    the Document Header (0xFE), which is only valid before the root value
    and is consumed by the root decoder, never here.
    """
    if b <= 0x01:
        return NULL
    if b <= 0x07:
        return INT64
    if b <= 0x0F:
        return FLOAT64
    if b <= 0x3F:
        return BINARY_FIXED
    if b <= 0x7F:
        return ARRAY
    if b <= 0x8F:
        return OBJECT
    if b <= 0xAF:
        return BINARY
    if b == SENTINEL:
        return SENTINEL
    if b == HEADER:
        raise SnowedDecodeError(
            "Document Header (0xFE) is only allowed once, before the root value"
        )
    if 0xE0 <= b <= 0xEF:
        raise SnowedDecodeError(
            f"Type byte 0x{b:02x} is a Vector element type, not valid as a value"
        )
    raise SnowedDecodeError(f"Reserved type byte 0x{b:02x}")


def binary_subtype(b: int) -> int:
    """Map a Binary-family byte of either form to its fixed-length number,
    so 0x91 and 0x11 both give 0x11 (String). Call only when
    ``base_type(b)`` is 0x10 or 0x90."""
    return b - 0x80 if b >= BINARY else b
