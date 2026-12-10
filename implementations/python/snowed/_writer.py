"""
Low-level Snowed binary writer.
"""
from __future__ import annotations

import struct

from ._decimal_text import canonical_decimal_text
from ._keys import nfc_key
from ._kv import canonical_key
from . import _typebyte
from ._types import (
    SnowedEncodeError,
    Target,
    _coerce_target,
    SnowedValue,
    _SVNull, _SVBool, _SVInt64, _SVUInt64, _SVFloat64, _SVDateTime,
    _SVBinary, _SVStr, _SVDecimal, _SVUuid, _SVArray, _SVObject,
    _SVKeyValueArray,
)
from ._varuint import encode_varuint


def _check_depth(depth: int, max_depth: int) -> None:
    """Raise if opening a container inside *depth* others would exceed *max_depth*.

    Spec §7.2: the root container is depth 1 and scalars don't count, so a
    container is allowed only while ``depth < max_depth``.
    """
    if depth >= max_depth:
        raise SnowedEncodeError(f"Maximum nesting depth {max_depth} exceeded")


class SnowedWriter:
    """Builds Snowed wire bytes into an in-memory buffer.

    *target* (spec §7.4) picks the Binary-family form: varuint lengths with
    type bytes 0x90–0x93 for 0.4, fixed 8-byte lengths with 0x10–0x13 for
    0.3. The writer never writes a Document Header by itself; the top-level
    encoding functions call :meth:`write_header` once, before the root.
    """

    def __init__(self, target: Target | str = Target.V0_4) -> None:
        self._buf = bytearray()
        self.target = _coerce_target(target)
        self._fixed_lengths = self.target is Target.V0_3

    def to_bytes(self) -> bytes:
        return bytes(self._buf)

    # ── Primitives ────────────────────────────────────────────────────────────

    def write_null(self) -> None:
        self._buf.append(0x00)

    def write_bool(self, value: bool) -> None:
        # Bool is a 1-byte type — the type byte IS the value (0x02=false, 0x03=true)
        self._buf.append(0x03 if value else 0x02)

    def write_int64(self, value: int) -> None:
        try:
            self._buf.append(0x04)
            self._buf += struct.pack("<q", value)
        except struct.error:
            raise SnowedEncodeError(
                f"Int64 value {value} is outside the signed 64-bit range"
            )

    def write_uint64(self, value: int) -> None:
        try:
            self._buf.append(0x05)
            self._buf += struct.pack("<Q", value)
        except struct.error:
            raise SnowedEncodeError(
                f"UInt64 value {value} is outside the unsigned 64-bit range"
            )

    def write_float64(self, value: float) -> None:
        self._buf.append(0x08)
        self._buf += struct.pack("<d", value)

    def write_datetime(self, millis: float) -> None:
        self._buf.append(0x09)
        self._buf += struct.pack("<d", millis)

    def write_header(self) -> None:
        """Write a Document Header (spec §7.3). Only valid at the start of a
        document, for target 0.4; raises for target 0.3."""
        if self._fixed_lengths:
            raise SnowedEncodeError("Target 0.3 never has a Document Header")
        if self._buf:
            raise SnowedEncodeError(
                "A Document Header may only be written before the root value"
            )
        self._buf.append(_typebyte.HEADER)
        self._buf += encode_varuint(_typebyte.HEADER_REVISION)

    def _write_binary_family(self, fixed_type: int, payload: bytes) -> None:
        """Write a Binary-family value. *fixed_type* is the 0x10–0x13 byte;
        target 0.4 writes it plus 0x80 with a varuint length (§5.7),
        target 0.3 as is with an 8-byte LE length (§5.7.1)."""
        if self._fixed_lengths:
            self._buf.append(fixed_type)
            self._buf += struct.pack("<Q", len(payload))
        else:
            self._buf.append(fixed_type | 0x80)
            self._buf += encode_varuint(len(payload))
        self._buf += payload

    def write_binary(self, data: bytes) -> None:
        self._write_binary_family(_typebyte.BINARY_FIXED, data)

    def write_string(self, value: str) -> None:
        self._write_binary_family(_typebyte.STRING_FIXED, value.encode("utf-8"))

    def write_decimal(self, value: str) -> None:
        """Write a Decimal from its text, validated and canonicalised (§5.9).

        Raises :exc:`SnowedEncodeError` if *value* isn't plain decimal
        notation (for example ``"NaN"``, ``"1e5"`` or ``"abc"``).
        """
        canonical = canonical_decimal_text(value)
        if canonical is None:
            raise SnowedEncodeError(
                f"Invalid Decimal string {value!r}: expected plain decimal "
                "notation (optional '-', digits, optional '.' and digits)"
            )
        self._write_binary_family(_typebyte.DECIMAL_FIXED, canonical.encode("utf-8"))

    def write_uuid(self, data: bytes) -> None:
        if len(data) != 16:
            raise SnowedEncodeError(f"UUID must be exactly 16 bytes, got {len(data)}")
        self._write_binary_family(_typebyte.UUID_FIXED, data)

    # ── Structures ────────────────────────────────────────────────────────────

    def write_array_begin(self) -> None:
        self._buf.append(0x40)

    def write_array_end(self) -> None:
        self._buf.append(0xFF)

    def write_kvarray_begin(self) -> None:
        self._buf.append(0x41)

    def write_kvarray_end(self) -> None:
        self._buf.append(0xFF)

    def write_pair_key(self) -> None:
        """Begin a pair Object and write its ``k`` key (spec §5.11.1)."""
        self._buf += b"\x80\x01k"

    def write_pair_value(self) -> None:
        """Write the ``v`` key of a pair Object, after its key value."""
        self._buf += b"\x01v"

    def write_pair_end(self) -> None:
        self._buf.append(0x00)

    def write_object_begin(self) -> None:
        self._buf.append(0x80)

    def write_object_end(self) -> None:
        self._buf.append(0x00)  # zero-length key terminates the object

    def write_key(self, key: str, seen: set[str] | None = None) -> None:
        """Write an object key, normalized to NFC (spec §6.1).

        The 1–255 byte limit applies to the normalized bytes. Pass the same
        *seen* set for every key of one object to reject keys that are equal
        after normalization.
        """
        normalized = nfc_key(key)
        if seen is not None:
            if normalized in seen:
                raise SnowedEncodeError(
                    f"Object key {key!r} collides with another key in the same "
                    f"object after NFC normalization ({normalized!r})"
                )
            seen.add(normalized)
        encoded = normalized.encode("utf-8")
        if not encoded:
            # A zero length byte is the object terminator (spec §6).
            raise SnowedEncodeError("Object key must not be empty")
        if len(encoded) > 255:
            raise SnowedEncodeError(
                f"Object key {key!r} exceeds the 255-byte UTF-8 limit "
                f"({len(encoded)} bytes after NFC normalization)"
            )
        self._buf.append(len(encoded))
        self._buf += encoded

    # ── SnowedValue dispatch ──────────────────────────────────────────────────

    def write_value(self, value: SnowedValue, *, depth: int = 0, max_depth: int = 64) -> None:
        """Write a :class:`SnowedValue` tree.

        *depth* is the number of containers already open around *value*; an
        Array or Object at ``depth >= max_depth`` raises (spec §7.2).
        """
        if isinstance(value, _SVNull):
            self.write_null()
        elif isinstance(value, _SVBool):
            self.write_bool(value.value)
        elif isinstance(value, _SVInt64):
            self.write_int64(value.value)
        elif isinstance(value, _SVUInt64):
            self.write_uint64(value.value)
        elif isinstance(value, _SVFloat64):
            self.write_float64(value.value)
        elif isinstance(value, _SVDateTime):
            self.write_datetime(value.millis)
        elif isinstance(value, _SVBinary):
            self.write_binary(value.data)
        elif isinstance(value, _SVStr):
            self.write_string(value.value)
        elif isinstance(value, _SVDecimal):
            self.write_decimal(value.value)
        elif isinstance(value, _SVUuid):
            self.write_uuid(value.bytes_)
        elif isinstance(value, _SVArray):
            _check_depth(depth, max_depth)
            self.write_array_begin()
            for elem in value.elements:
                self.write_value(elem, depth=depth + 1, max_depth=max_depth)
            self.write_array_end()
        elif isinstance(value, _SVKeyValueArray):
            # The Key-Value Array and each pair Object are containers (§7.2).
            _check_depth(depth, max_depth)
            self.write_kvarray_begin()
            seen_keys: set[object] = set()
            for k, v in value.pairs:
                _check_depth(depth + 1, max_depth)
                ck = canonical_key(k)
                if ck in seen_keys:
                    # A decoder must reject duplicate keys (§5.11.1), so
                    # don't write bytes that can't be read back.
                    raise SnowedEncodeError(
                        f"Duplicate key {k!r} in SnowedValue.KeyValueArray"
                    )
                seen_keys.add(ck)
                self.write_pair_key()
                self.write_value(k, depth=depth + 2, max_depth=max_depth)
                self.write_pair_value()
                self.write_value(v, depth=depth + 2, max_depth=max_depth)
                self.write_pair_end()
            self.write_kvarray_end()
        elif isinstance(value, _SVObject):
            _check_depth(depth, max_depth)
            self.write_object_begin()
            seen: set[str] = set()
            for k, v in value.entries.items():
                self.write_key(k, seen)
                self.write_value(v, depth=depth + 1, max_depth=max_depth)
            self.write_object_end()
        else:
            raise SnowedEncodeError(
                f"Cannot write unknown SnowedValue subtype {type(value).__name__}"
            )
