"""
Snowed decoder: wire bytes → Python values.
"""
from __future__ import annotations

import dataclasses
import datetime
import decimal
import struct
import uuid
from typing import Annotated, Any, Callable, Iterator, TypeVar, get_args, get_origin, get_type_hints

from ._decimal_text import PLAIN_DECIMAL
from ._keys import nfc_key
from ._kv import canonical_key
from . import _typebyte
from ._reader import SnowedReader, _ReaderBase
from ._types import (
    SnowedDecodeError,
    SnowedUInt64,
    SnowedValue,
    _SVNull, _SVBool, _SVInt64, _SVUInt64, _SVFloat64, _SVDateTime,
    _SVBinary, _SVStr, _SVDecimal, _SVUuid, _SVArray, _SVObject,
    _SVKeyValueArray, _UInt64Marker, Map,
)

T = TypeVar("T")


def _decimal_string(data: bytes) -> str:
    try:
        s = data.decode("utf-8")
    except UnicodeDecodeError as e:
        raise SnowedDecodeError(f"Invalid UTF-8 in Decimal value: {e}") from e
    if not PLAIN_DECIMAL.fullmatch(s):
        raise SnowedDecodeError(f"Invalid Decimal string {s!r}")
    return s


# ── Object keys (spec §6.1) ───────────────────────────────────────────────────

def _read_key(reader: _ReaderBase) -> tuple[str, bytes] | None:
    """Read one object key. Returns ``None`` at the object terminator,
    otherwise the NFC-normalized key and its raw bytes."""
    key_len = reader.read_byte()
    if key_len == 0x00:
        return None
    key_bytes = reader.read_bytes(key_len)
    try:
        key = key_bytes.decode("utf-8")
    except UnicodeDecodeError as e:
        raise SnowedDecodeError(f"Invalid UTF-8 in object key: {e}") from e
    normalized = nfc_key(key)
    if normalized is not key:
        # Every decoded key must be encodable again (§6.1).
        size = len(normalized.encode("utf-8"))
        if size > 255:
            raise SnowedDecodeError(
                f"Object key {key!r} is {size} UTF-8 bytes after NFC "
                f"normalization; the limit is 255"
            )
    return normalized, key_bytes


def _check_key(key: str, key_bytes: bytes, raw_by_key: dict[str, bytes]) -> None:
    """Fail if *key* matches an earlier key of the same object only after
    normalization. Byte-identical keys are duplicates, handled by the caller
    (the last value wins)."""
    previous = raw_by_key.setdefault(key, key_bytes)
    if previous != key_bytes:
        raise SnowedDecodeError(
            f"Object keys {previous!r} and {key_bytes!r} collide after NFC "
            f"normalization ({key!r})"
        )


# ── Key-Value Arrays (spec §5.11.1) ──────────────────────────────────────────

def _check_container_depth(reader: _ReaderBase, depth: int) -> None:
    if depth >= reader.max_depth:
        raise SnowedDecodeError(
            f"Maximum nesting depth {reader.max_depth} exceeded"
        )


def _iter_pairs(
    reader: _ReaderBase,
    depth: int,
    read_key: Callable[[int, _ReaderBase, int], Any],
    read_value: Callable[[int, _ReaderBase, int], Any],
) -> Iterator[tuple[Any, Any]]:
    """Read the pairs of a Key-Value Array whose 0x41 type byte has been
    consumed, yielding ``(key, value)`` for each pair Object. The callbacks
    take ``(type_byte, reader, depth)``. The Key-Value Array is at *depth*
    and each pair Object at *depth* + 1 (§7.2)."""
    _check_container_depth(reader, depth)
    while True:
        etype = reader.read_type_byte()
        if etype == 0xFF:
            return
        if SnowedReader.base_type(etype) != 0x80:
            raise SnowedDecodeError(
                f"Key-Value Array element must be a pair Object, got type byte "
                f"0x{etype:02x}"
            )
        _check_container_depth(reader, depth + 1)
        have_k = have_v = False
        key: Any = None
        value: Any = None
        while True:
            name_len = reader.read_byte()
            if name_len == 0x00:
                break
            name = reader.read_bytes(name_len)
            vtype = reader.read_type_byte()
            if vtype == 0xFF:  # sentinel in value position ends the pair
                break
            if name == b"k" and not have_k:
                key = read_key(vtype, reader, depth + 2)
                have_k = True
            elif name == b"v" and not have_v:
                value = read_value(vtype, reader, depth + 2)
                have_v = True
            else:
                raise SnowedDecodeError(
                    f"Key-Value Array pair Object must have exactly the keys "
                    f"'k' and 'v'; found {name!r}"
                )
        if not have_k:
            raise SnowedDecodeError("Key-Value Array pair Object is missing 'k'")
        if not have_v:
            raise SnowedDecodeError("Key-Value Array pair Object is missing 'v'")
        yield key, value


def _value_reader(type_byte: int, reader: _ReaderBase, depth: int) -> SnowedValue:
    return _decode_value_with_type(type_byte, reader, depth=depth)


def _native_reader(type_byte: int, reader: _ReaderBase, depth: int) -> Any:
    return _decode_with_type(type_byte, reader, depth=depth)


def _duplicate_key_error(key: SnowedValue) -> SnowedDecodeError:
    return SnowedDecodeError(f"Duplicate key {key!r} in Key-Value Array")


def _decode_kvarray_value(reader: _ReaderBase, depth: int) -> _SVKeyValueArray:
    pairs: list[tuple[SnowedValue, SnowedValue]] = []
    seen: set[object] = set()
    for key, value in _iter_pairs(reader, depth, _value_reader, _value_reader):
        ck = canonical_key(key)
        if ck in seen:
            raise _duplicate_key_error(key)
        seen.add(ck)
        pairs.append((key, value))
    return _SVKeyValueArray(pairs)


def _to_native(value: SnowedValue) -> Any:
    """Convert a decoded :class:`SnowedValue` to what :func:`decode` returns
    for the same bytes."""
    if isinstance(value, _SVNull):
        return None
    if isinstance(value, (_SVBool, _SVInt64, _SVFloat64, _SVStr)):
        return value.value
    if isinstance(value, _SVUInt64):
        return SnowedUInt64(value.value)
    if isinstance(value, _SVDateTime):
        return datetime.datetime.fromtimestamp(
            value.millis / 1000.0, tz=datetime.timezone.utc
        )
    if isinstance(value, _SVBinary):
        return value.data
    if isinstance(value, _SVDecimal):
        return decimal.Decimal(value.value)
    if isinstance(value, _SVUuid):
        return uuid.UUID(bytes=value.bytes_)
    if isinstance(value, _SVArray):
        return [_to_native(e) for e in value.elements]
    if isinstance(value, _SVObject):
        return {k: _to_native(v) for k, v in value.entries.items()}
    if isinstance(value, _SVKeyValueArray):
        return _to_native_map(value.pairs)
    raise SnowedDecodeError(f"Unknown SnowedValue subtype {type(value).__name__}")


def _to_native_map(pairs: Any) -> Map:
    """Build a :class:`Map` from ``(SnowedValue key, native value)`` pairs.
    Keys must be distinct on the wire (checked here) and as Python dict keys
    (e.g. Int64 ``1``, Float64 ``1.0`` and Bool ``True`` collide)."""
    result = Map()
    seen: set[object] = set()
    for key, value in pairs:
        ck = canonical_key(key)
        if ck in seen:
            raise _duplicate_key_error(key)
        seen.add(ck)
        native_key = _to_native(key)
        try:
            present = native_key in result
        except TypeError:
            raise SnowedDecodeError(
                f"Key-Value Array key {key!r} is not hashable as a Python "
                f"{type(native_key).__name__}, so it can't be a dict key; "
                f"use snowed.loads_value() to decode it"
            ) from None
        if present:
            raise SnowedDecodeError(
                f"Key-Value Array keys collide as Python dict keys: {key!r} "
                f"equals an earlier key ({native_key!r})"
            )
        result[native_key] = value
    return result


# ── Native decode (returns Python built-in types) ─────────────────────────────

def decode(reader: _ReaderBase, *, depth: int = 0) -> Any:
    """Decode one value from *reader*, returning native Python types.
    A Document Header is not accepted here; see :func:`decode_root`."""
    type_byte = reader.read_type_byte()
    return _decode_with_type(type_byte, reader, depth=depth)


def decode_root(reader: _ReaderBase) -> tuple[int | None, Any]:
    """Decode a document's root value, after an optional Document Header
    (spec §7.3). Returns ``(revision, value)``; *revision* is ``None``
    without a header."""
    revision, type_byte = reader.read_root_type_byte()
    return revision, _decode_with_type(type_byte, reader, depth=0)


def _decode_with_type(type_byte: int, reader: _ReaderBase, *, depth: int) -> Any:
    base = SnowedReader.base_type(type_byte)

    if base == 0x00:  # Null family
        return None

    if base == 0x04:  # Int64 family
        if type_byte == 0x02:
            return False  # Bool false — type byte only, no payload
        if type_byte == 0x03:
            return True   # Bool true — type byte only, no payload
        if type_byte == 0x05:  # UInt64 — return wrapper to preserve round-trip type
            return SnowedUInt64(reader.read_le64_unsigned())
        # 0x04 and unknown Int subtypes (0x06, 0x07)
        return reader.read_le64_signed()

    if base == 0x08:  # Float64 family
        raw = reader.read_le64_unsigned()
        value = struct.unpack("<d", struct.pack("<Q", raw))[0]
        if type_byte == 0x09:  # DateTime
            return datetime.datetime.fromtimestamp(
                value / 1000.0, tz=datetime.timezone.utc
            )
        return value

    if base == 0x10 or base == 0x90:  # Binary family, either length form
        data = reader.read_binary_payload(base)
        subtype = _typebyte.binary_subtype(type_byte)
        if subtype == 0x11:  # String
            try:
                return data.decode("utf-8")
            except UnicodeDecodeError as e:
                raise SnowedDecodeError(f"Invalid UTF-8 in String value: {e}") from e
        if subtype == 0x12:  # Decimal
            return decimal.Decimal(_decimal_string(data))
        if subtype == 0x13:  # UUID
            if len(data) != 16:
                raise SnowedDecodeError(
                    f"UUID payload must be 16 bytes, got {len(data)}"
                )
            return uuid.UUID(bytes=data)
        # unknown Binary subtype → raw bytes
        return data

    if type_byte == 0x41:  # Key-Value Array → snowed.Map
        return _to_native_map(
            _iter_pairs(reader, depth, _value_reader, _native_reader)
        )

    if base == 0x40:  # Array family
        if depth >= reader.max_depth:
            raise SnowedDecodeError(
                f"Maximum nesting depth {reader.max_depth} exceeded"
            )
        result: list[Any] = []
        while True:
            peeked = reader.peek_byte()
            if peeked == 0xFF:
                reader.read_byte()  # consume sentinel
                break
            item = decode(reader, depth=depth + 1)
            result.append(item)
        return result

    if base == 0x80:  # Object family
        if depth >= reader.max_depth:
            raise SnowedDecodeError(
                f"Maximum nesting depth {reader.max_depth} exceeded"
            )
        result_dict: dict[str, Any] = {}
        raw_by_key: dict[str, bytes] = {}
        while True:
            entry = _read_key(reader)
            if entry is None:
                break
            key, key_bytes = entry
            vtype = reader.read_type_byte()
            if vtype == 0xFF:  # sentinel in value position ends the object
                break
            _check_key(key, key_bytes, raw_by_key)
            value = _decode_with_type(vtype, reader, depth=depth + 1)
            result_dict[key] = value
        return result_dict

    if type_byte == 0xFF:
        raise SnowedDecodeError(
            "Unexpected sentinel byte (0xFF) in value position"
        )

    raise SnowedDecodeError(f"Unknown type byte 0x{type_byte:02x}")


# ── SnowedValue decode (type-preserving) ─────────────────────────────────────

def decode_value(reader: _ReaderBase, *, depth: int = 0) -> SnowedValue:
    """Decode one value from *reader*, returning a type-preserving :class:`SnowedValue`.
    A Document Header is not accepted here; see :func:`decode_value_root`."""
    type_byte = reader.read_type_byte()
    return _decode_value_with_type(type_byte, reader, depth=depth)


def decode_value_root(reader: _ReaderBase) -> tuple[int | None, SnowedValue]:
    """Like :func:`decode_root`, returning a :class:`SnowedValue`."""
    revision, type_byte = reader.read_root_type_byte()
    return revision, _decode_value_with_type(type_byte, reader, depth=0)


def _decode_value_with_type(
    type_byte: int, reader: _ReaderBase, *, depth: int
) -> SnowedValue:
    base = SnowedReader.base_type(type_byte)

    if base == 0x00:
        return SnowedValue.Null()

    if base == 0x04:
        if type_byte == 0x02:
            return _SVBool(False)
        if type_byte == 0x03:
            return _SVBool(True)
        if type_byte == 0x05:
            return _SVUInt64(reader.read_le64_unsigned())
        return _SVInt64(reader.read_le64_signed())

    if base == 0x08:
        raw = reader.read_le64_unsigned()
        value = struct.unpack("<d", struct.pack("<Q", raw))[0]
        if type_byte == 0x09:
            return _SVDateTime(value)
        return _SVFloat64(value)

    if base == 0x10 or base == 0x90:  # Binary family, either length form
        data = reader.read_binary_payload(base)
        subtype = _typebyte.binary_subtype(type_byte)
        if subtype == 0x11:
            try:
                return _SVStr(data.decode("utf-8"))
            except UnicodeDecodeError as e:
                raise SnowedDecodeError(f"Invalid UTF-8 in String: {e}") from e
        if subtype == 0x12:
            return _SVDecimal(_decimal_string(data))
        if subtype == 0x13:
            if len(data) != 16:
                raise SnowedDecodeError(
                    f"UUID payload must be 16 bytes, got {len(data)}"
                )
            return _SVUuid(data)
        return _SVBinary(data)

    if type_byte == 0x41:
        return _decode_kvarray_value(reader, depth)

    if base == 0x40:
        if depth >= reader.max_depth:
            raise SnowedDecodeError(
                f"Maximum nesting depth {reader.max_depth} exceeded"
            )
        elements: list[SnowedValue] = []
        while True:
            peeked = reader.peek_byte()
            if peeked == 0xFF:
                reader.read_byte()
                break
            elements.append(decode_value(reader, depth=depth + 1))
        return _SVArray(elements)

    if base == 0x80:
        if depth >= reader.max_depth:
            raise SnowedDecodeError(
                f"Maximum nesting depth {reader.max_depth} exceeded"
            )
        entries: dict[str, SnowedValue] = {}
        raw_by_key: dict[str, bytes] = {}
        while True:
            entry = _read_key(reader)
            if entry is None:
                break
            key, key_bytes = entry
            vtype = reader.read_type_byte()
            if vtype == 0xFF:
                break
            _check_key(key, key_bytes, raw_by_key)
            entries[key] = _decode_value_with_type(vtype, reader, depth=depth + 1)
        return _SVObject(entries)

    if type_byte == 0xFF:
        raise SnowedDecodeError("Unexpected sentinel (0xFF) in value position")

    raise SnowedDecodeError(f"Unknown type byte 0x{type_byte:02x}")


# ── Dataclass decode ──────────────────────────────────────────────────────────

def decode_dataclass(reader: _ReaderBase, cls: type[T], *, depth: int = 0) -> T:
    """
    Decode a document's root Object (after an optional Document Header)
    into an instance of the ``@dataclass`` *cls*.

    - Unknown keys in the wire data are ignored by default.
    - Fields absent in the wire data use their dataclass default values.
    """
    if not dataclasses.is_dataclass(cls):
        raise SnowedDecodeError(f"{cls.__name__} is not a dataclass")

    _revision, type_byte = reader.read_root_type_byte()
    if type_byte == 0x41:
        raw = _read_record_from_kvarray(reader, depth)
    elif SnowedReader.base_type(type_byte) == 0x80:
        raw = _read_record_from_object(reader, depth)
    else:
        raise SnowedDecodeError(
            f"Expected Object (0x80) or Key-Value Array (0x41) for dataclass, "
            f"got 0x{type_byte:02x}"
        )

    # Resolve type hints (including Annotated) to handle uint64 fields
    try:
        hints = get_type_hints(cls, include_extras=True)
    except Exception:
        hints = {}

    fields = dataclasses.fields(cls)  # type: ignore[arg-type]
    kwargs: dict[str, Any] = {}

    for f in fields:
        # Wire keys are NFC; normalize the field name so one declared in
        # another form (e.g. via dataclasses.make_dataclass) still matches.
        wire_name = nfc_key(f.name)
        if wire_name in raw:
            value = raw[wire_name]
            hint = hints.get(f.name)
            # For Annotated[int, snowed.uint64] fields, unwrap SnowedUInt64 → int
            if _is_uint64_annotated(hint) and isinstance(value, SnowedUInt64):
                value = value.value
            kwargs[f.name] = value
        elif f.default is not dataclasses.MISSING:
            kwargs[f.name] = f.default
        elif f.default_factory is not dataclasses.MISSING:  # type: ignore[misc]
            kwargs[f.name] = f.default_factory()  # type: ignore[misc]
        # else: missing required field — let the dataclass constructor raise

    try:
        return cls(**kwargs)  # type: ignore[return-value]
    except TypeError as e:
        raise SnowedDecodeError(
            f"Failed to construct {cls.__name__}: {e}"
        ) from e


def _read_record_from_object(reader: _ReaderBase, depth: int) -> dict[str, Any]:
    """Read an Object's fields into a dict (handles field reordering)."""
    _check_container_depth(reader, depth)
    raw: dict[str, Any] = {}
    raw_by_key: dict[str, bytes] = {}
    while True:
        entry = _read_key(reader)
        if entry is None:
            break
        key, key_bytes = entry
        vtype = reader.read_type_byte()
        if vtype == 0xFF:
            break
        _check_key(key, key_bytes, raw_by_key)
        raw[key] = _decode_with_type(vtype, reader, depth=depth + 1)
    return raw


def _read_record_from_kvarray(reader: _ReaderBase, depth: int) -> dict[str, Any]:
    """Read a record from a Key-Value Array whose keys are all Strings
    (spec §5.11.1). Keys are normalized to NFC; two keys equal after
    normalization, or a key that isn't a String, are decode errors."""
    raw: dict[str, Any] = {}
    for key, value in _iter_pairs(reader, depth, _value_reader, _native_reader):
        if not isinstance(key, _SVStr):
            raise SnowedDecodeError(
                f"Record field name must be a String, got {key!r} in a "
                f"Key-Value Array"
            )
        name = nfc_key(key.value)
        if name in raw:
            raise SnowedDecodeError(
                f"Record field name {key.value!r} is a duplicate of another "
                f"key after NFC normalization ({name!r})"
            )
        raw[name] = value
    return raw


def _is_uint64_annotated(hint: object) -> bool:
    if get_origin(hint) is Annotated:
        return any(isinstance(a, _UInt64Marker) for a in get_args(hint)[1:])
    return False
