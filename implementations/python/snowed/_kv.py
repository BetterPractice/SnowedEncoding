"""
Key-Value Array helpers (spec §5.11.1).
"""
from __future__ import annotations

import struct
from typing import Hashable

from ._types import (
    SnowedValue,
    _SVNull, _SVBool, _SVInt64, _SVUInt64, _SVFloat64, _SVDateTime,
    _SVBinary, _SVStr, _SVDecimal, _SVUuid, _SVArray, _SVObject,
    _SVKeyValueArray,
)


def _bits(value: float) -> int:
    return struct.unpack("<Q", struct.pack("<d", value))[0]


def canonical_key(value: SnowedValue) -> Hashable:
    """Return a hashable form of *value* such that two keys are equal by
    Snowed type and value exactly when their canonical forms are equal.

    Float64 and DateTime compare by bit pattern (so ``0.0`` and ``-0.0``
    differ, and equal NaN payloads match); Arrays and Key-Value Arrays compare
    element by element in order; Objects compare as unordered sets of
    (key, value). Object keys are already NFC once decoded.
    """
    if isinstance(value, _SVNull):
        return (0x00,)
    if isinstance(value, _SVBool):
        return (0x03 if value.value else 0x02,)
    if isinstance(value, _SVInt64):
        return (0x04, value.value)
    if isinstance(value, _SVUInt64):
        return (0x05, value.value)
    if isinstance(value, _SVFloat64):
        return (0x08, _bits(value.value))
    if isinstance(value, _SVDateTime):
        return (0x09, _bits(value.millis))
    if isinstance(value, _SVBinary):
        return (0x10, bytes(value.data))
    if isinstance(value, _SVStr):
        return (0x11, value.value)
    if isinstance(value, _SVDecimal):
        return (0x12, value.value)
    if isinstance(value, _SVUuid):
        return (0x13, bytes(value.bytes_))
    if isinstance(value, _SVArray):
        return (0x40, tuple(canonical_key(e) for e in value.elements))
    if isinstance(value, _SVKeyValueArray):
        return (
            0x41,
            tuple((canonical_key(k), canonical_key(v)) for k, v in value.pairs),
        )
    if isinstance(value, _SVObject):
        return (
            0x80,
            frozenset((k, canonical_key(v)) for k, v in value.entries.items()),
        )
    raise TypeError(f"Unknown SnowedValue subtype {type(value).__name__}")
