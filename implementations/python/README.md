# Snowed for Python

A Python implementation of the [Snowed binary serialization format](../../spec/snowed-spec.md) (spec 0.4.0-draft).

Requires Python 3.10+. No external dependencies.

---

## Quick Start

```python
import snowed
from dataclasses import dataclass

@dataclass
class Point:
    x: int
    y: int

p = Point(3, -7)
data = snowed.dumps(p)          # bytes
back = snowed.loads_dataclass(data, Point)
assert back == p
```

---

## API

### `snowed.dumps(obj, *, max_depth=64, target=Target.V0_4, header=True) -> bytes`

Encodes `obj` to Snowed wire bytes. Accepts any supported Python value (see type mapping below). Raises `SnowedEncodeError` if it can't be encoded. `target` and `header` are described in [Encoding target and Document Header](#encoding-target-and-document-header).

### `snowed.loads(data, *, max_depth=64) -> object`

Decodes Snowed wire bytes (`bytes`, `bytearray` or `memoryview`) to native Python types. Objects decode as `dict`, Key-Value Arrays as `snowed.Map`, arrays as `list`. The data may start with a Document Header. Raises `SnowedDecodeError` for invalid input, including trailing bytes after the root value.

### `snowed.loads_value(data, *, max_depth=64) -> SnowedValue`

Decodes to a type-preserving `SnowedValue` tree. Use this when you need to distinguish Int64 from UInt64 on round-trips, or when the structure is not known at compile time.

### `snowed.loads_dataclass(data, cls, *, max_depth=64) -> cls`

Decodes a root Object (or a Key-Value Array with String keys) into an instance of the `@dataclass` `cls`. See [Dataclasses](#dataclasses).

### `snowed.dump(obj, fp, *, max_depth=64, target=Target.V0_4, header=True)` / `snowed.load(fp, *, max_depth=64)`

Stream equivalents of `dumps` / `loads`. `dump` writes one complete document (with its own header, by default) with `fp.write(bytes)`. `load` reads one document from a binary stream with `fp.read(n)`: the optional header and the root value, and **nothing after them** (spec §7.1). A stream that carries several documents is read with one `load` call each; bytes after the value stay in the stream rather than raising. A stream that ends inside a value raises `SnowedDecodeError`.

```python
buf = io.BytesIO()
snowed.dump({"seq": 1}, buf)
snowed.dump({"seq": 2}, buf)
buf.seek(0)
snowed.load(buf)   # {'seq': 1}
snowed.load(buf)   # {'seq': 2}
```

### `snowed.header_revision(data) -> int | None`

Returns the revision named by the Document Header at the start of `data`, or `None` if there is none. Only the header is read. Raises `SnowedDecodeError` if the revision is a malformed varuint.

---

## Type Mapping

| Python type | Snowed wire type | Notes |
|---|---|---|
| `None` | Null (0x00) | |
| `bool` | Bool (0x02/0x03) | Checked before `int` — `bool` subclasses `int` |
| `int` | Int64 (0x04) | Default for all plain `int` values |
| `SnowedUInt64(n)` | UInt64 (0x05) | Explicit wrapper to force unsigned encoding |
| `float` | Float64 (0x08) | |
| `datetime.datetime` | DateTime (0x09) | Must be timezone-aware; encoded as UTC ms since epoch |
| `bytes` / `bytearray` | Binary (0x90) | 0x10 for target 0.3 |
| `str` | String (0x91) | 0x11 for target 0.3 |
| `decimal.Decimal` | Decimal (0x92) | 0x12 for target 0.3. Canonicalised per §5.9, exactly at any precision; NaN, sNaN and ±Infinity raise `SnowedEncodeError` |
| `uuid.UUID` | UUID (0x93) | 0x13 for target 0.3. `uuid.UUID.bytes` is RFC 4122 order; no swap needed |
| `list` / `tuple` | Array (0x40) | |
| `dict` with only `str` keys | Object (0x80) | Keys exactly `str` (not subclasses such as `StrEnum`); `{}` counts. Normalized to NFC (see [Object keys](#object-keys)) |
| any other `dict` | Key-Value Array (0x41) | Keys encoded as ordinary values; see [Maps and records](#maps-and-records) |
| `snowed.Map` | Key-Value Array (0x41) | Always, whatever the key types |
| `@dataclass` | Object (0x80) | Fields encoded by name; see field annotations below |
| `SnowedValue` | (dispatch) | Type-preserving value; written according to its subtype |

### Decoding (native mode — `loads`)

| Snowed wire type | Python type returned |
|---|---|
| Null | `None` |
| Bool | `bool` |
| Int64 | `int` |
| UInt64 | `SnowedUInt64` — preserves type for round-trips |
| Float64 | `float` |
| DateTime | `datetime.datetime` (UTC, timezone-aware) |
| Binary | `bytes` |
| String | `str` |
| Decimal | `decimal.Decimal` |
| UUID | `uuid.UUID` |
| Array | `list` |
| Key-Value Array | `snowed.Map` (a `dict` subclass) |
| Object | `dict[str, ...]` |

---

## Integers: Int64 vs UInt64

All plain Python `int` values encode as Int64 (0x04) by default. To encode as UInt64 (0x05) use `SnowedUInt64`:

```python
from snowed import SnowedUInt64

# Dynamic encoding
data = snowed.dumps(SnowedUInt64(2**63))

# In a dataclass field, use the Annotated marker
from typing import Annotated
import snowed

@dataclass
class Counter:
    count: Annotated[int, snowed.uint64]  # encodes as UInt64
    offset: int                           # encodes as Int64 (default)
```

`SnowedUInt64` values decoded via `loads()` are returned as `SnowedUInt64` instances, preserving the wire type for re-encoding.

---

## Dataclasses

`@dataclass` instances encode as Snowed Objects. Field names are used as keys (normalized to NFC, like every key). Decode back into a dataclass with `snowed.loads_dataclass(data, MyClass)`.

```python
from dataclasses import dataclass, field
from typing import Annotated
import snowed

@dataclass
class Document:
    title: str
    revision: Annotated[int, snowed.uint64]
    tags: list[str] = field(default_factory=list)

doc = Document(title="Spec", revision=1, tags=["v1", "draft"])
data = snowed.dumps(doc)
back = snowed.loads_dataclass(data, Document)
```

Fields are encoded in declaration order, and every field is encoded, including one equal to its default. On decode, fields missing from the data take their defaults, and unknown keys are ignored. Only the root Object is decoded into `cls`: a field whose type is itself a dataclass receives the decoded `dict`.

---

## Maps and records

Snowed distinguishes **records** (Objects, 0x80: fields known by name) from **maps** (Key-Value Arrays, 0x41: keys are data, spec §5.11.1). Every other implementation writes maps as Key-Value Arrays and records as Objects. A Python `dict` is commonly both, so Python decides by the value:

| Python value | Written as |
|---|---|
| Dataclass | Object |
| Plain `dict` whose keys are all exactly `str` (`type(k) is str`); includes `{}` | Object |
| Any other `dict` (an `int`, `UUID`, `tuple`, `StrEnum`, … key) | Key-Value Array |
| `snowed.Map(...)` | Key-Value Array |
| Dataclass field annotated as a mapping (`dict`, `dict[...]`, `Mapping[...]`, `snowed.Map`, also inside `Optional`/`Annotated`) | Key-Value Array |

```python
snowed.dumps({"a": 1})              # Object
snowed.dumps({1: "one"})            # Key-Value Array, key Int64 1
snowed.dumps(snowed.Map({"a": 1}))  # Key-Value Array, key String "a"
```

Map keys are values, not field names: they keep their own type (Int64 `1` is not the string `"1"`), and String keys are not NFC-normalized and have no 255-byte limit. A tuple key is written as an Array.

**Decoding.** `loads()` returns a `dict` for an Object and a `snowed.Map` for a Key-Value Array, so re-encoding keeps the form. It raises `SnowedDecodeError` when two pairs have the same key on the wire (compared by Snowed type and value; Float64 by bit pattern), when two keys are distinct on the wire but equal as Python dict keys (Float64 `0.0` and `-0.0`, Int64 `1` and Bool `True`, Int64 `1` and Float64 `1.0`), and when a key isn't hashable (an Array or Object key decodes to a `list` or `dict`). Use `loads_value()` for those: `SnowedValue.KeyValueArray` keeps any key.

`loads_dataclass` accepts a Key-Value Array whose keys are all Strings as the record: keys are normalized to NFC and matched to field names. Two keys equal after normalization, or a non-String key, raise `SnowedDecodeError`. Mapping-typed fields receive a `dict` from an Object or a `snowed.Map` from a Key-Value Array; key and value types are not checked or converted.

---

## Object keys

Keys are normalized to Unicode NFC (spec §6.1) with `unicodedata.normalize("NFC", ...)`; pure-ASCII keys skip the normalizer.

- **Encoding** writes the NFC form of every key (`dict`, dataclass field, `SnowedValue.Object`). The 1–255 byte limit applies to the normalized UTF-8 bytes, which can be shorter or longer than the original. Two keys in one object that are equal after NFC (for example `"é"` and `"e\u0301"`) raise `SnowedEncodeError`.
- **Decoding** returns NFC keys, and `loads_dataclass` matches them against NFC field names, so a key written as `"e\u0301"` reaches a field named `é`. Two keys in one object whose bytes differ but which are equal after NFC raise `SnowedDecodeError`, as does a key whose NFC form is longer than 255 bytes. Byte-identical duplicate keys are not a collision: the last value wins.

---

## Special Types

### `SnowedDecimal`

A thin wrapper over `str` for when you want to encode a decimal string directly without going through `decimal.Decimal`:

```python
snowed.dumps(SnowedDecimal("3.14159"))
```

The text must be plain decimal notation (optional `-`, digits, optional `.` and digits). It is written in canonical form (`"001.50"` → `"1.5"`, `"-0"` → `"0"`); anything else, such as `"NaN"`, `"1e5"` or `"abc"`, raises `SnowedEncodeError`. The same applies to `SnowedValue.Decimal`.

Decoded decimals are exact. `loads` builds `decimal.Decimal` from the wire string, which never rounds to the context precision, so a 50-digit value from another platform reads back unchanged.

### `SnowedUUID`

A wrapper over 16 raw bytes (RFC 4122 order) for low-level UUID handling:

```python
snowed.dumps(SnowedUUID(some_16_bytes))
```

### `SnowedDateTime`

A wrapper over a `float` milliseconds-since-epoch value for low-level DateTime handling:

```python
snowed.dumps(SnowedDateTime(1_700_000_000_000.0))
```

---

## SnowedValue

For dynamic / schema-less encoding and decoding:

```python
value = snowed.SnowedValue.Object({
    "name": snowed.SnowedValue.Str("Alice"),
    "score": snowed.SnowedValue.Int64(42),
})
data = snowed.dumps(value)
back = snowed.loads_value(data)
assert isinstance(back, snowed.SnowedValue.Object)
```

`SnowedValue.KeyValueArray(pairs)` holds a map as an ordered tuple of `(key, value)` pairs (`.pairs`), where each key is any `SnowedValue`:

```python
m = snowed.SnowedValue.KeyValueArray([
    (snowed.SnowedValue.Int64(1), snowed.SnowedValue.Str("one")),
])
```

Encoding one with two equal keys raises `SnowedEncodeError`.

---

## Configuration

All encode and decode functions accept a `max_depth` keyword argument (default: 64). Arrays, Key-Value Arrays, their pair Objects and Objects (including dataclasses) count toward the depth (a value inside a Key-Value Array is two levels deeper), the root container is depth 1, and scalars don't count. Encoding a structure nested deeper than `max_depth` raises `SnowedEncodeError`, so `dumps` never produces bytes that `loads` with the same limit rejects. Decoding one raises `SnowedDecodeError`.

```python
data = snowed.dumps(obj, max_depth=128)
obj  = snowed.loads(data, max_depth=128)
obj  = snowed.loads_dataclass(data, MyClass, max_depth=128)
```

---

## Encoding target and Document Header

`dumps` and `dump` take two options (spec §7.3, §7.4):

- **`target`**: `snowed.Target.V0_4` (default) or `snowed.Target.V0_3`. The strings `"0.4"` and `"0.3"` are accepted too. Any other value raises `SnowedEncodeError`; there is no fallback.
- **`header`**: `True` (default) writes a Document Header, `FE 01`, once at the start of each document. `False` suppresses it. Target 0.3 never writes one.

| Target | Binary / String / Decimal / UUID | Document Header |
|---|---|---|
| `V0_4` (default) | 0x90 / 0x91 / 0x92 / 0x93, varuint length | `FE 01`, unless `header=False` |
| `V0_3` | 0x10 / 0x11 / 0x12 / 0x13, 8-byte little-endian length | never |

Every other type is written the same way for both targets. Use target 0.3 while some readers still only know 0.3: they misread 0.4 data.

```python
snowed.dumps("hi")                          # FE 01 91 02 68 69
snowed.dumps("hi", header=False)            # 91 02 68 69
snowed.dumps("hi", target=snowed.Target.V0_3)
# 11 02 00 00 00 00 00 00 00 68 69
```

The header is written only by `dumps` / `dump`, before the root value. Nested values (dataclass fields, list elements, `SnowedValue` children) never get one.

**Decoding** accepts a header before the root value, whatever revision it names (including 0 and revisions newer than 1); the revision never changes how the document is parsed. A malformed revision varuint, a header with no value after it, or 0xFE anywhere else a value is expected (a second header, an Array element, an Object value, a Key-Value Array key or value) raises `SnowedDecodeError`. Use `snowed.header_revision(data)` to read the revision.

## Binary-family forms

Binary, String, Decimal and UUID each have two forms, and decoding accepts both, in any mix within one document. They decode to the same value with the same checks (UTF-8 for String, plain decimal syntax for Decimal, exactly 16 bytes for UUID):

- **0x90–0x93** (and unknown 0x94–0xAF): a minimal unsigned LEB128 `varuint` length (spec §3.3), 1 byte for lengths up to 127, at most 10. Decoding raises `SnowedDecodeError` for a non-minimal length (such as `85 00` for 5), one above 2⁶⁴ − 1, or one cut off by the end of input.
- **0x10–0x13** (and unknown 0x14–0x3F): the legacy fixed 8-byte little-endian length (spec §5.7.1), written only for target 0.3.

In both forms a length longer than the remaining input is a decode error. Vector (0x94) is a draft type and isn't implemented: it decodes as Binary.

## Forward Compatibility and reserved bytes

Unknown type bytes below 0xB0 are rounded down to the nearest base type per §4.4 of the spec:

| Unknown byte range | Decoded as |
|---|---|
| 0x01 | Null |
| 0x06–0x07 | Int64 |
| 0x0A–0x0F | Float64 |
| 0x14–0x3F | Binary (fixed length) |
| 0x42–0x7F | Array (sentinel still terminates) |
| 0x81–0x8F | Object |
| 0x94–0xAF | Binary (varuint length) |

Bytes from 0xB0 up are never rounded down (§4.5). Reserved bytes (0xB0–0xDF, 0xF0–0xFD), Vector element types (0xE0–0xEF) and the Document Header marker (0xFE) raise `SnowedDecodeError` wherever a value is expected, including in a dataclass field that isn't declared and would otherwise be ignored. The encoder never writes them. In an Object's key-length position, these bytes are ordinary key lengths (144–255 bytes).

---

## Running Tests

```bash
cd implementations/python
python3 -m venv .venv
.venv/bin/pip install pytest -q
.venv/bin/pytest
```
