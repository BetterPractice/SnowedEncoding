"""
Low-level Snowed binary reader.
"""
from __future__ import annotations

import struct

from ._types import SnowedDecodeError
from ._varuint import read_varuint


class SnowedReader:
    """Reads Snowed wire bytes from a ``bytes`` buffer."""

    def __init__(self, data: bytes, max_depth: int = 64) -> None:
        self._data = memoryview(data)
        self._pos = 0
        self.max_depth = max_depth

    # ── Position helpers ──────────────────────────────────────────────────────

    @property
    def remaining(self) -> int:
        return len(self._data) - self._pos

    def is_exhausted(self) -> bool:
        return self._pos >= len(self._data)

    # ── Byte-level reads ──────────────────────────────────────────────────────

    def read_byte(self) -> int:
        if self._pos >= len(self._data):
            raise SnowedDecodeError("Unexpected end of input")
        b = self._data[self._pos]
        self._pos += 1
        return b

    def peek_byte(self) -> int:
        if self._pos >= len(self._data):
            raise SnowedDecodeError("Unexpected end of input")
        return self._data[self._pos]

    def read_bytes(self, n: int) -> bytes:
        if self._pos + n > len(self._data):
            raise SnowedDecodeError(
                f"Unexpected end of input: need {n} bytes, have {self.remaining}"
            )
        result = bytes(self._data[self._pos : self._pos + n])
        self._pos += n
        return result

    def read_type_byte(self) -> int:
        return self.read_byte()

    # ── Numeric reads ─────────────────────────────────────────────────────────

    def read_le64_unsigned(self) -> int:
        """Read 8 little-endian bytes and return as an unsigned Python int."""
        raw = self.read_bytes(8)
        return struct.unpack("<Q", raw)[0]

    def read_le64_signed(self) -> int:
        """Read 8 little-endian bytes and return as a signed Python int."""
        raw = self.read_bytes(8)
        return struct.unpack("<q", raw)[0]

    def read_varuint(self) -> int:
        """Read a minimal unsigned LEB128 integer (spec §3.3)."""
        return read_varuint(self.read_byte)

    def read_length_prefixed_bytes(self) -> bytes:
        """Read a varuint length prefix (§3.3) followed by that many bytes."""
        length = self.read_varuint()
        return self.read_bytes(length)

    # ── Forward-compatibility helper ──────────────────────────────────────────

    @staticmethod
    def base_type(b: int) -> int:
        """
        Classify a type byte by its base type (parsing layout), per §4.3–§4.5.

        Unknown bytes round down to the nearest base type (§4.4):
          0x00–0x01 → Null  (0x00)
          0x02–0x07 → Int64 (0x04)  (0x02/0x03 are Booleans, handled by callers)
          0x08–0x0F → Float64 (0x08)
          0x10–0x3F → Binary (0x10)
          0x40–0x7F → Array  (0x40)
          0x80–0x8F → Object (0x80)
          0xFF      → Sentinel

        0x90–0xFE are reserved (§4.5): they belong to no base type and are
        never rounded down, so this raises :class:`SnowedDecodeError`. Every
        value-dispatch path goes through here, so a reserved byte anywhere a
        value is expected is a decode error. (Object key lengths are read
        with :meth:`read_byte` and never classified, so 0x90–0xFE stay valid
        key lengths.)
        """
        if b <= 0x01:
            return 0x00
        if b <= 0x07:
            return 0x04
        if b <= 0x0F:
            return 0x08
        if b <= 0x3F:
            return 0x10
        if b <= 0x7F:
            return 0x40
        if b <= 0x8F:
            return 0x80
        if b <= 0xFE:
            raise SnowedDecodeError(
                f"Reserved type byte 0x{b:02x} (0x90–0xFE are reserved, §4.5)"
            )
        return 0xFF
