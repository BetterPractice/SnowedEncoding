"""
Key-Value Array (0x41) tests: maps vs records (spec §5.11.1 and
spec/platform-limitations.md "Maps and records").
"""
from __future__ import annotations

import datetime
import decimal
import enum
import io
import struct
import uuid
from dataclasses import dataclass, field
from typing import Any, Mapping, Optional

import pytest

import snowed
from snowed import SnowedDecodeError, SnowedEncodeError, SnowedUInt64, SnowedValue

NFC_E = "é"
NFD_E = "é"
U = uuid.UUID("550e8400-e29b-41d4-a716-446655440000")


def wire(hex_str: str) -> bytes:
    return bytes.fromhex(hex_str)


def kv_wire(*pairs: tuple[bytes, bytes]) -> bytes:
    """Build a Key-Value Array from encoded keys and values."""
    out = bytearray([0x41])
    for k, v in pairs:
        out += b"\x80\x01k" + k + b"\x01v" + v + b"\x00"
    out.append(0xFF)
    return bytes(out)


def enc(v: Any) -> bytes:
    return snowed.dumps(v)


def f64(x: float) -> bytes:
    return b"\x08" + struct.pack("<d", x)


SPEC_EXAMPLE = wire(
    "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 11 03 00 00 00 00 00 00 00 6F 6E 65 00"
    " 80 01 6B 04 02 00 00 00 00 00 00 00 01 76 11 03 00 00 00 00 00 00 00 74 77 6F 00 FF"
)


# enum.StrEnum is 3.11+; on 3.10 a (str, Enum) mixin is the same kind of
# str subclass.
if hasattr(enum, "StrEnum"):
    class Color(enum.StrEnum):  # type: ignore[no-redef]
        RED = "red"
        BLUE = "blue"
else:
    class Color(str, enum.Enum):  # type: ignore[no-redef]
        RED = "red"
        BLUE = "blue"


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2


# ── Dynamic values ────────────────────────────────────────────────────────────

class TestSnowedValueKeyValueArray:
    def test_spec_example_decodes(self):
        v = snowed.loads_value(SPEC_EXAMPLE)
        assert v == SnowedValue.KeyValueArray([
            (SnowedValue.Int64(1), SnowedValue.Str("one")),
            (SnowedValue.Int64(2), SnowedValue.Str("two")),
        ])

    def test_round_trip_bytes(self):
        assert snowed.dumps(snowed.loads_value(SPEC_EXAMPLE)) == SPEC_EXAMPLE

    def test_empty(self):
        assert snowed.dumps(SnowedValue.KeyValueArray([])) == wire("41 FF")
        assert snowed.loads_value(wire("41 FF")) == SnowedValue.KeyValueArray([])

    def test_distinct_from_array(self):
        assert SnowedValue.KeyValueArray([]) != SnowedValue.Array([])

    def test_order_preserved(self):
        v = SnowedValue.KeyValueArray([
            (SnowedValue.Int64(2), SnowedValue.Null()),
            (SnowedValue.Int64(1), SnowedValue.Null()),
        ])
        assert snowed.loads_value(snowed.dumps(v)) == v
        assert v != SnowedValue.KeyValueArray(list(reversed(v.pairs)))

    def test_structured_keys(self):
        v = SnowedValue.KeyValueArray([
            (SnowedValue.Object({"id": SnowedValue.Int64(7)}), SnowedValue.Bool(True)),
            (SnowedValue.Array([SnowedValue.Int64(1)]), SnowedValue.Bool(False)),
            (SnowedValue.KeyValueArray([]), SnowedValue.Null()),
        ])
        assert snowed.loads_value(snowed.dumps(v)) == v

    def test_hash_and_repr(self):
        a = SnowedValue.KeyValueArray([(SnowedValue.Int64(1), SnowedValue.Null())])
        b = SnowedValue.KeyValueArray([(SnowedValue.Int64(1), SnowedValue.Null())])
        assert hash(a) == hash(b)
        assert len({a, b}) == 1
        assert repr(a).startswith("SnowedValue.KeyValueArray(")

    def test_duplicate_key_encode_raises(self):
        v = SnowedValue.KeyValueArray([
            (SnowedValue.Int64(1), SnowedValue.Null()),
            (SnowedValue.Int64(1), SnowedValue.Null()),
        ])
        with pytest.raises(SnowedEncodeError):
            snowed.dumps(v)

    def test_zero_and_negative_zero_are_distinct(self):
        v = SnowedValue.KeyValueArray([
            (SnowedValue.Float64(0.0), SnowedValue.Int64(1)),
            (SnowedValue.Float64(-0.0), SnowedValue.Int64(2)),
        ])
        assert snowed.loads_value(snowed.dumps(v)).pairs[1][1] == SnowedValue.Int64(2)

    def test_nan_keys_compare_by_bits(self):
        nan = f64(float("nan"))
        with pytest.raises(SnowedDecodeError):
            snowed.loads_value(kv_wire((nan, enc(1)), (nan, enc(2))))

    def test_object_keys_in_any_order_are_duplicates(self):
        k1 = enc({"a": 1, "b": 2})
        k2 = enc({"b": 2, "a": 1})
        assert k1 != k2
        with pytest.raises(SnowedDecodeError):
            snowed.loads_value(kv_wire((k1, enc(1)), (k2, enc(2))))

    def test_int64_and_uint64_keys_differ(self):
        data = kv_wire((enc(1), enc(1)), (enc(SnowedUInt64(1)), enc(2)))
        assert len(snowed.loads_value(data).pairs) == 2

    def test_many_pairs(self):
        v = SnowedValue.KeyValueArray(
            [(SnowedValue.Int64(i), SnowedValue.Int64(i)) for i in range(20000)]
        )
        assert snowed.loads_value(snowed.dumps(v)) == v

    def test_depth_counts_pair_objects(self):
        v = SnowedValue.KeyValueArray([(SnowedValue.Int64(1), SnowedValue.Null())])
        snowed.dumps(v, max_depth=2)
        with pytest.raises(SnowedEncodeError):
            snowed.dumps(v, max_depth=1)
        data = snowed.dumps(v)
        snowed.loads_value(data, max_depth=2)
        with pytest.raises(SnowedDecodeError):
            snowed.loads_value(data, max_depth=1)

    def test_empty_needs_one_level(self):
        snowed.loads_value(wire("41 FF"), max_depth=1)
        with pytest.raises(SnowedEncodeError):
            snowed.dumps(SnowedValue.KeyValueArray([]), max_depth=0)


# ── Pair structure errors, for every decode entry point ──────────────────────

_BAD = {
    "element_not_object": "41 04 01 00 00 00 00 00 00 00 FF",
    "missing_v": "41 80 01 6B 04 01 00 00 00 00 00 00 00 00 FF",
    "missing_k": "41 80 01 76 04 01 00 00 00 00 00 00 00 00 FF",
    "extra_key": "41 80 01 6B 11 01 00 00 00 00 00 00 00 61 01 76 04 02 00 00 00 00 00 00 00"
                 " 01 78 04 03 00 00 00 00 00 00 00 00 FF",
    "repeated_k": "41 80 01 6B 11 01 00 00 00 00 00 00 00 61 01 6B 11 01 00 00 00 00 00 00 00 62"
                  " 01 76 00 00 FF",
    "unterminated": "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 00 00",
}


@dataclass
class _Rec:
    a: int = 0


@pytest.mark.parametrize("hex_str", _BAD.values(), ids=list(_BAD))
@pytest.mark.parametrize(
    "decode",
    [snowed.loads, snowed.loads_value, lambda d: snowed.loads_dataclass(d, _Rec)],
    ids=["loads", "loads_value", "loads_dataclass"],
)
def test_malformed_pairs_fail(decode, hex_str):
    with pytest.raises(SnowedDecodeError):
        decode(wire(hex_str))


def test_v_before_k_accepted():
    data = wire("41 80 01 76 04 09 00 00 00 00 00 00 00 01 6B 04 01 00 00 00 00 00 00 00 00 FF")
    assert snowed.loads(data) == {1: 9}


# ── Encoding: which dicts are maps ────────────────────────────────────────────

class TestDictForm:
    def test_empty_dict_is_object(self):
        assert snowed.dumps({}) == wire("80 00")

    def test_str_keyed_dict_is_object(self):
        assert snowed.dumps({"a": 1})[0] == 0x80

    def test_int_keyed_dict_is_kvarray(self):
        assert snowed.dumps({1: "one", 2: "two"}) == SPEC_EXAMPLE

    def test_mixed_keys_are_kvarray(self):
        data = snowed.dumps({"a": 1, 2: 3})
        assert data[0] == 0x41
        assert snowed.loads(data) == {"a": 1, 2: 3}

    def test_str_enum_keys_are_kvarray(self):
        data = snowed.dumps({Color.RED: 1, Color.BLUE: 2})
        assert data[0] == 0x41
        back = snowed.loads(data)
        assert type(back) is snowed.Map
        assert back == {"red": 1, "blue": 2}
        # Re-encoding the decoded Map keeps the Key-Value Array form.
        assert snowed.dumps(back) == data

    def test_one_str_subclass_key_makes_kvarray(self):
        assert snowed.dumps({"a": 1, Color.RED: 2})[0] == 0x41

    def test_map_is_kvarray(self):
        data = snowed.dumps(snowed.Map({"a": 1}))
        assert data == kv_wire((enc("a"), enc(1)))

    def test_empty_map(self):
        assert snowed.dumps(snowed.Map()) == wire("41 FF")
        back = snowed.loads(wire("41 FF"))
        assert type(back) is snowed.Map and back == {}

    def test_object_decodes_to_plain_dict(self):
        back = snowed.loads(snowed.dumps({"a": 1}))
        assert type(back) is dict

    def test_map_keys_not_normalized_and_unlimited(self):
        long_key = "x" * 300
        m = snowed.Map({NFD_E: 1, long_key: 2, "": 3})
        back = snowed.loads(snowed.dumps(m))
        assert list(back) == [NFD_E, long_key, ""]

    def test_dict_key_too_long_is_still_object_error(self):
        with pytest.raises(SnowedEncodeError):
            snowed.dumps({"x" * 256: 1})

    def test_nested_maps_keep_form(self):
        v = {"outer": snowed.Map({"a": {1: 2}}), "plain": {"b": 1}}
        back = snowed.loads(snowed.dumps(v))
        assert type(back) is dict
        assert type(back["outer"]) is snowed.Map
        assert type(back["outer"]["a"]) is snowed.Map
        assert type(back["plain"]) is dict
        assert snowed.dumps(back) == snowed.dumps(v)

    def test_map_repr(self):
        assert repr(snowed.Map({1: 2})) == "snowed.Map({1: 2})"

    def test_streaming(self):
        buf = io.BytesIO()
        snowed.dump({1: "a"}, buf)
        buf.seek(0)
        assert snowed.load(buf) == {1: "a"}

    def test_map_depth(self):
        snowed.dumps({1: 1}, max_depth=2)
        with pytest.raises(SnowedEncodeError):
            snowed.dumps({1: 1}, max_depth=1)
        with pytest.raises(SnowedEncodeError):
            snowed.dumps({1: [1]}, max_depth=2)


# ── Typed map round-trips ─────────────────────────────────────────────────────

@pytest.mark.parametrize(
    "mapping",
    [
        snowed.Map({"a": 1, "b": 2}),
        {1: "one", -2: "minus two"},
        {Level.LOW: "low", Level.HIGH: "high"},
        {U: "uuid"},
        {decimal.Decimal("1.5"): 1},
        {(1, "a"): 1},  # tuple → Array key
        {None: 0, True: 1, 2.5: 2, b"\x00": 3},
        {SnowedUInt64(2**64 - 1): "max"},
        {datetime.datetime(2024, 1, 1, tzinfo=datetime.timezone.utc): 1},
    ],
    ids=["str", "int", "int_enum", "uuid", "decimal", "tuple", "misc", "uint64", "datetime"],
)
def test_map_round_trip(mapping):
    data = snowed.dumps(mapping)
    assert data[0] == 0x41
    try:
        back = snowed.loads(data)
    except SnowedDecodeError as e:
        # Tuple keys decode as lists, which aren't hashable.
        assert "loads_value" in str(e)
        assert isinstance(snowed.loads_value(data), SnowedValue.KeyValueArray)
        return
    assert type(back) is snowed.Map
    assert back == mapping


def test_unhashable_key_error_points_to_loads_value():
    data = snowed.dumps({(1, 2): "x"})
    with pytest.raises(SnowedDecodeError, match="loads_value"):
        snowed.loads(data)
    with pytest.raises(SnowedDecodeError, match="loads_value"):
        snowed.loads(kv_wire((enc({"a": 1}), enc(1))))


class TestPlatformDuplicates:
    def test_zero_and_negative_zero_collide_in_loads(self):
        data = kv_wire((f64(0.0), enc(1)), (f64(-0.0), enc(2)))
        assert len(snowed.loads_value(data).pairs) == 2
        with pytest.raises(SnowedDecodeError, match="collide"):
            snowed.loads(data)

    def test_int_and_bool_collide_in_loads(self):
        data = kv_wire((enc(1), enc("a")), (enc(True), enc("b")))
        assert len(snowed.loads_value(data).pairs) == 2
        with pytest.raises(SnowedDecodeError):
            snowed.loads(data)

    def test_int_and_float_collide_in_loads(self):
        with pytest.raises(SnowedDecodeError):
            snowed.loads(kv_wire((enc(1), enc(1)), (f64(1.0), enc(2))))

    def test_wire_duplicate_fails_loads(self):
        with pytest.raises(SnowedDecodeError, match="Duplicate"):
            snowed.loads(kv_wire((enc("a"), enc(1)), (enc("a"), enc(2))))

    def test_nested_duplicate_fails(self):
        inner = kv_wire((enc(1), enc(1)), (enc(1), enc(2)))
        with pytest.raises(SnowedDecodeError):
            snowed.loads(enc([None]) [:-1] + inner + b"\xff")


# ── Dataclasses ───────────────────────────────────────────────────────────────

@dataclass
class _WithMaps:
    by_id: dict[int, str] = field(default_factory=dict)
    by_name: Mapping[str, int] = field(default_factory=dict)
    tagged: snowed.Map = field(default_factory=snowed.Map)
    maybe: Optional[dict[str, int]] = None
    bare: dict = field(default_factory=dict)
    record: Any = None


class TestDataclassMaps:
    def test_mapping_fields_written_as_kvarray(self):
        obj = _WithMaps(
            by_id={1: "a"}, by_name={"x": 1}, tagged=snowed.Map({"y": 2}),
            maybe={"z": 3}, bare={"w": 4}, record={"r": 5},
        )
        v = snowed.loads_value(snowed.dumps(obj))
        assert isinstance(v, SnowedValue.Object)
        for name in ("by_id", "by_name", "tagged", "maybe", "bare"):
            assert isinstance(v.entries[name], SnowedValue.KeyValueArray), name
        # A str-keyed dict in an untyped field is a record.
        assert isinstance(v.entries["record"], SnowedValue.Object)
        assert v.entries["maybe"] == SnowedValue.KeyValueArray(
            [(SnowedValue.Str("z"), SnowedValue.Int64(3))]
        )

    def test_none_in_optional_map_field(self):
        v = snowed.loads_value(snowed.dumps(_WithMaps()))
        assert v.entries["maybe"] == SnowedValue.Null()

    def test_round_trip(self):
        obj = _WithMaps(by_id={1: "a", 2: "b"}, by_name={"x": 1})
        back = snowed.loads_dataclass(snowed.dumps(obj), _WithMaps)
        assert back.by_id == {1: "a", 2: "b"}
        assert type(back.by_name) is snowed.Map
        assert back.by_name == {"x": 1}

    def test_map_field_accepts_object(self):
        data = snowed.dumps({"by_name": {"x": 1}, "bare": {}})
        back = snowed.loads_dataclass(data, _WithMaps)
        assert back.by_name == {"x": 1}
        assert back.bare == {}


@dataclass
class _Point:
    x: int = 0
    y: int = 0


@dataclass
class _Cafe:
    café: int = 0  # NFC field name


class TestRecordFromKeyValueArray:
    def test_string_keyed_kvarray(self):
        data = snowed.dumps(snowed.Map({"y": 2, "x": 1, "extra": 3}))
        assert snowed.loads_dataclass(data, _Point) == _Point(1, 2)

    def test_nfd_key_matches_nfc_field(self):
        data = kv_wire((enc(f"caf{NFD_E}"), enc(7)))
        assert snowed.loads_dataclass(data, _Cafe) == _Cafe(7)

    def test_nfc_collision_fails(self):
        data = kv_wire((enc(f"caf{NFC_E}"), enc(1)), (enc(f"caf{NFD_E}"), enc(2)))
        with pytest.raises(SnowedDecodeError, match="NFC"):
            snowed.loads_dataclass(data, _Cafe)

    def test_exact_duplicate_fails(self):
        data = kv_wire((enc("x"), enc(1)), (enc("x"), enc(2)))
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(data, _Point)

    def test_non_string_key_fails(self):
        data = kv_wire((enc("x"), enc(1)), (enc(1), enc(2)))
        with pytest.raises(SnowedDecodeError, match="String"):
            snowed.loads_dataclass(data, _Point)

    def test_empty_kvarray(self):
        assert snowed.loads_dataclass(wire("41 FF"), _Point) == _Point()

    def test_depth(self):
        data = snowed.dumps(snowed.Map({"x": 1}))
        snowed.loads_dataclass(data, _Point, max_depth=2)
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(data, _Point, max_depth=1)

    def test_array_still_rejected(self):
        with pytest.raises(SnowedDecodeError):
            snowed.loads_dataclass(wire("40 FF"), _Point)
