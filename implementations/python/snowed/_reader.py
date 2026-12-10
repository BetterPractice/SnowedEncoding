"""
Low-level Snowed binary readers: one over an in-memory buffer, one over a
binary stream.
"""
from __future__ import annotations

import struct
from typing import Any

from . import _typebyte
from ._types import SnowedDecodeError
from ._varuint import read_varuint


class _ReaderBase:
    """Wire-level reads built on ``read_byte`` / ``peek_byte`` / ``read_bytes``,
    which subclasses provide."""

    max_depth: int

    def read_byte(self) -> int:  # pragma: no cover - abstract
        raise NotImplementedError

    def peek_byte(self) -> int:  # pragma: no cover - abstract
        raise NotImplementedError

    def read_bytes(self, n: int) -> bytes:  # pragma: no cover - abstract
        raise NotImplementedError

    def read_type_byte(self) -> int:
        return self.read_byte()

    # ── Numeric reads ─────────────────────────────────────────────────────────

    def read_le64_unsigned(self) -> int:
        """Read 8 little-endian bytes and return as an unsigned Python int."""
        return struct.unpack("<Q", self.read_bytes(8))[0]

    def read_le64_signed(self) -> int:
        """Read 8 little-endian bytes and return as a signed Python int."""
        return struct.unpack("<q", self.read_bytes(8))[0]

    def read_varuint(self) -> int:
        """Read a minimal unsigned LEB128 integer (spec §3.3)."""
        return read_varuint(self.read_byte)

    def read_binary_payload(self, base: int) -> bytes:
        """Read a Binary-family length and payload. *base* is the value's
        base type: 0x10 for the fixed 8-byte LE length (§5.7.1), 0x90 for
        the varuint length (§5.7)."""
        if base == _typebyte.BINARY_FIXED:
            length = self.read_le64_unsigned()
        else:
            length = self.read_varuint()
        return self.read_bytes(length)

    # ── Document Header (spec §7.3) ───────────────────────────────────────────

    def read_root_type_byte(self) -> tuple[int | None, int]:
        """Read an optional Document Header and the root value's type byte.

        Returns ``(revision, type_byte)``, where *revision* is ``None`` when
        there is no header. Any revision value is accepted; a malformed
        varuint, or a header with no value after it, is a decode error.
        A second 0xFE is returned as the type byte and rejected by the
        value decoder like any byte that isn't a value.
        """
        type_byte = self.read_type_byte()
        if type_byte != _typebyte.HEADER:
            return None, type_byte
        revision = self.read_varuint()
        try:
            type_byte = self.read_type_byte()
        except SnowedDecodeError:
            raise SnowedDecodeError(
                "Document Header is not followed by a root value"
            ) from None
        return revision, type_byte

    # ── Forward-compatibility helper ──────────────────────────────────────────

    @staticmethod
    def base_type(b: int) -> int:
        """Round a type byte down to its base type (§4.4); raises for
        reserved, Vector element type and Document Header bytes (§4.5).
        See :func:`snowed._typebyte.base_type`."""
        return _typebyte.base_type(b)


class SnowedReader(_ReaderBase):
    """Reads Snowed wire bytes from a ``bytes`` buffer."""

    def __init__(self, data: bytes, max_depth: int = 64) -> None:
        self._data = memoryview(data)
        self._pos = 0
        self.max_depth = max_depth

    @property
    def remaining(self) -> int:
        return len(self._data) - self._pos

    def is_exhausted(self) -> bool:
        return self._pos >= len(self._data)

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


# Largest single read() request, so a hostile length can't make the stream
# allocate a huge buffer before any data arrives.
_CHUNK = 1 << 20


class SnowedStreamReader(_ReaderBase):
    """Reads Snowed wire bytes from a binary file-like object.

    Reads exactly the bytes of each value and nothing after it (spec §7.1),
    so several values can be read from one stream in turn. ``peek_byte`` is
    used only inside Arrays, where the peeked byte always belongs to the
    Array, so no byte is held back once a root value is complete.
    """

    def __init__(self, fp: Any, max_depth: int = 64) -> None:
        self._fp = fp
        self._peeked: int | None = None
        self.max_depth = max_depth

    def _read_raw(self, n: int) -> bytes:
        chunk = self._fp.read(min(n, _CHUNK))
        if chunk is None:
            raise SnowedDecodeError("Stream returned no data (non-blocking read)")
        if len(chunk) == n:
            return bytes(chunk)
        buf = bytearray(chunk)
        while len(buf) < n:
            if not chunk:
                raise SnowedDecodeError(
                    f"Unexpected end of input: need {n} bytes, have {len(buf)}"
                )
            chunk = self._fp.read(min(n - len(buf), _CHUNK))
            if chunk is None:
                raise SnowedDecodeError("Stream returned no data (non-blocking read)")
            buf += chunk
        return bytes(buf)

    def read_byte(self) -> int:
        if self._peeked is not None:
            b, self._peeked = self._peeked, None
            return b
        data = self._fp.read(1)
        if not data:
            raise SnowedDecodeError("Unexpected end of input")
        return data[0]

    def peek_byte(self) -> int:
        if self._peeked is None:
            self._peeked = self.read_byte()
        return self._peeked

    def read_bytes(self, n: int) -> bytes:
        if n == 0:
            return b""
        if self._peeked is not None:
            first = bytes([self.read_byte()])
            return first + self._read_raw(n - 1) if n > 1 else first
        return self._read_raw(n)
