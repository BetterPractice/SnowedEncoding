# Snowed Binary Encoding Specification

**Version:** 0.4.0-draft

---

## 1. Overview

Snowed is a self-describing binary data serialization format designed for encoding nested structures where values are frequently binary blobs. It provides a compact, streaming-friendly encoding with a type system logically similar to JSON, enriched with native binary and DateTime types.

---

## 2. Design Goals

- **Binary-first** — Optimized for use cases where binary blobs are common field values, without requiring base64 or string encoding.
- **Self-describing** — No external schema is required. Type information is embedded in the encoding.
- **Native DateTime** — A dedicated DateTime type eliminates the fragile convention of encoding dates as strings.
- **Streaming-friendly** — A complete value can be read from a stream without prior knowledge of total document length.
- **Forward-compatible** — Parsers encountering unknown type bytes degrade gracefully by treating them as their nearest known base type. Blocks of type bytes are reserved for future layouts (§4.5).
- **Backward-compatible** — Decoders read data written to earlier versions of this specification, and encoders can target an earlier version (§7.4).
- **Zero dependencies** — Implementations require only the host language's standard library.

---

## 3. Conventions

### 3.1 Byte Order

All fixed-width multi-byte integer and floating-point values are encoded in **little-endian** byte order. Variable-length integers (§3.3) also put the least significant bits first.

### 3.2 Notation

Byte sequences in this document are written as space-separated hexadecimal values prefixed with `0x`, e.g.:

```
0x04 0x2A 0x00 0x00 0x00 0x00 0x00 0x00 0x00
```

### 3.3 Variable-Length Integers (ULEB128)

The length field of the varuint Binary family (0x90–0xAF, §5.7), the Vector element count (§5.14) and the Document Header revision (§7.3) are **unsigned LEB128** integers, written `varuint` in this document.

The value is split into 7-bit groups, least significant group first. Each group is written as one byte: the low 7 bits hold the group, and the high bit (`0x80`) is set on every byte except the last.

**Encoding:**
```
repeat:
    byte = value & 0x7F
    value = value >> 7
    if value != 0: byte = byte | 0x80
    write byte
until value == 0
```

**Examples:**

| Value | Bytes |
|---|---|
| 0 | `0x00` |
| 5 | `0x05` |
| 127 | `0x7F` |
| 128 | `0x80 0x01` |
| 300 | `0xAC 0x02` |
| 16,383 | `0xFF 0x7F` |
| 16,384 | `0x80 0x80 0x01` |
| 2⁶⁴ − 1 | `0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0x01` |

**Range.** A `varuint` holds an unsigned 64-bit value, so it is 1 to 10 bytes long.

**Exactly one encoding per value.** Encoders must write the shortest form, as the algorithm above does. Decoders must fail with a decode error on:

1. **A non-minimal encoding**: a final byte of `0x00` in an encoding longer than one byte. For example, `0x85 0x00` for the value 5 is an error. The only valid encoding of 0 is the single byte `0x00`.
2. **Overflow**: an encoding longer than 10 bytes, or a 10th byte greater than `0x01`. Either would hold a value above 2⁶⁴ − 1.
3. **Truncation**: input that ends while the high bit of the last byte read is still set.

> **Note:** Because padding is not allowed, an encoder must know a payload's length before it writes the length field. It can't reserve a fixed-width field and fill it in afterwards.

---

## 4. Type System

### 4.1 Type Indicator Byte

Every Snowed value begins with a single **type indicator byte** that identifies the type and determines how the remaining bytes of the value are interpreted.

### 4.2 Defined Types

| Decimal | Hex  | Name          | Kind               |
|---------|------|---------------|--------------------|
| 0       | 0x00 | Null          | Base type          |
| 2       | 0x02 | Boolean False | Defined value      |
| 3       | 0x03 | Boolean True  | Defined value      |
| 4       | 0x04 | Int64         | Base type          |
| 5       | 0x05 | UInt64        | Subtype of Int64   |
| 8       | 0x08 | Float64       | Base type          |
| 9       | 0x09 | DateTime      | Subtype of Float64 |
| 16      | 0x10 | Binary (fixed length) | Base type — legacy (§5.7) |
| 17      | 0x11 | String (fixed length) | Subtype of Binary (fixed length) — legacy |
| 18      | 0x12 | Decimal (fixed length) | Subtype of Binary (fixed length) — legacy |
| 19      | 0x13 | UUID (fixed length) | Subtype of Binary (fixed length) — legacy |
| 64      | 0x40 | Array         | Base type          |
| 65      | 0x41 | Key-Value Array | Subtype of Array |
| 128     | 0x80 | Object        | Base type          |
| 144     | 0x90 | Binary        | Base type          |
| 145     | 0x91 | String        | Subtype of Binary  |
| 146     | 0x92 | Decimal       | Subtype of Binary  |
| 147     | 0x93 | UUID          | Subtype of Binary  |
| 148     | 0x94 | Vector        | Subtype of Binary (§5.14) |
| 176–223 | 0xB0–0xDF | *Reserved* | Decode error (§4.5) |
| 224–239 | 0xE0–0xEF | *Vector element types* | Valid only as a Vector's element type; none defined yet (§4.5, §5.14) |
| 240–253 | 0xF0–0xFD | *Reserved* | Decode error (§4.5) |
| 254     | 0xFE | Document Header | Metadata before the root value only; decode error elsewhere (§7.3) |
| 255     | 0xFF | Sentinel      | Base type          |

### 4.3 Base Types and Subtype Ranges

A **base type** defines a **parsing layout** — how many bytes to read and how to interpret them. Every type indicator byte below 0xB0 belongs to exactly one base type's range. Defined subtypes (such as DateTime and String) share their base type's binary layout; they extend or constrain its semantics.

| Base Type | Hex  | Range         | Layout                                     |
|-----------|------|---------------|--------------------------------------------|
| Null      | 0x00 | 0x00–0x03     | 1 byte (type indicator only)               |
| Int64     | 0x04 | 0x04–0x07     | 1-byte indicator + 8 bytes (integer)       |
| Float64   | 0x08 | 0x08–0x0F     | 1-byte indicator + 8 bytes (IEEE 754)      |
| Binary (fixed length) | 0x10 | 0x10–0x3F | 1-byte indicator + 8-byte length + N bytes (legacy) |
| Array     | 0x40 | 0x40–0x7F     | 1-byte indicator + elements + Sentinel     |
| Object    | 0x80 | 0x80–0x8F     | 1-byte indicator + key-value pairs + terminator |
| Binary    | 0x90 | 0x90–0xAF     | 1-byte indicator + varuint length + N bytes |
| Sentinel  | 0xFF | 0xFF          | 1 byte (type indicator only)               |

The remaining bytes belong to no base type: 0xB0–0xDF and 0xF0–0xFD are reserved, 0xE0–0xEF are Vector element types (§4.5), and 0xFE is the Document Header (§7.3).

> **Note on Booleans:** Boolean False (0x02) and Boolean True (0x03) fall within the Null base range (0x00–0x03) but are fully specified single-byte values. A compliant parser handles them explicitly before applying the base-type round-down rule.

### 4.4 Forward Compatibility

When a parser encounters a type indicator byte below 0xB0 that is **not** in the defined type table (§4.2), it **rounds down to the nearest base type** and parses the value using that base type's layout. The value is returned typed as the base type.

**Algorithm:** Given an unknown type byte X below 0xB0, the applicable base type B is the largest value in `{0x00, 0x04, 0x08, 0x10, 0x40, 0x80, 0x90}` such that B ≤ X. Bytes from 0xB0 up are never rounded down (§4.5).

**Examples:**

| Unknown Byte | Nearest Base | Parsing Behavior |
|---|---|---|
| 0x01 | Null (0x00) | Single byte; return Null |
| 0x06 | Int64 (0x04) | Read 8 bytes; return as Int64 |
| 0x0A | Float64 (0x08) | Read 8 bytes; return as Float64 |
| 0x14 | Binary, fixed length (0x10) | Read 8-byte length, then that many bytes; return as Binary |
| 0x42 | Array (0x40) | Read elements until Sentinel; return as Array |
| 0x81 | Object (0x80) | Read key-value pairs until terminator; return as Object |
| 0x95 | Binary (0x90) | Read varuint length, then that many bytes; return as Binary |
| 0xC0 | *None* — reserved | Decode error (§4.5) |

**Defined subtypes and older parsers:** A parser that does not implement UInt64 (0x05) will parse it as Int64 — values ≤ Int64 max are preserved correctly; larger values will appear as negative numbers. A parser that does not implement DateTime (0x09) will parse it as Float64 — the raw millisecond value is preserved. A parser that does not implement String, Decimal, UUID or Vector will parse them as Binary — the raw bytes are preserved and remain decodeable.

**Parsers for 0.3 and earlier.** Those drafts had no varuint Binary family, no reserved bytes and no Document Header. They round every byte from 0x80 to 0xFE down to Object, so they can't read a document written for 0.4: it fails with a misleading error or, in the worst case, decodes to the wrong value. Write for such parsers by targeting 0.3 (§7.4).

### 4.5 Reserved and Vector-Only Type Bytes

These bytes belong to no base type and are never rounded down:

| Range | Meaning |
|---|---|
| 0xB0–0xDF, 0xF0–0xFD | **Reserved** for future types whose layout doesn't match any base type |
| 0xE0–0xEF | **Vector element types** (§5.14). None are defined yet; the list will be set before 0.4 is released |

- **Encoders** must never write a reserved byte, and must write a Vector element type byte only in a Vector's `element_type` field.
- **Decoders** must fail with a decode error when they read one of these bytes wherever a value is expected: the root, an Array element, an Object value, or a Key-Value Array key or value.
- **0xFE**, the Document Header marker, is valid only immediately before the root value (§7.3). Anywhere else a value is expected, it is a decode error, exactly like a reserved byte.
- **Key-length position is not affected.** A byte from 0x90 to 0xFF read where an Object key length is expected is a key length (144–255 bytes), as in §6.

> **Rationale:** A future type in a reserved range would have a layout that no current parser knows, so a parser can't tell where the value ends and can't skip it. Failing is the only safe behavior. A future type that shares an existing layout goes in that base type's subtype range instead, where older parsers degrade gracefully (§4.4). The varuint Binary range (0x95–0xAF) holds any future type that can be written as a length and a payload.

---

## 5. Value Encoding

### 5.1 Null

**Type byte:** `0x00`

No bytes follow the type indicator. The type indicator is the complete encoding of a Null value.

```
0x00
```

### 5.2 Boolean

**Type byte:** `0x02` (False) | `0x03` (True)

No bytes follow the type indicator. The type indicator encodes both type and value.

```
0x02        → false
0x03        → true
```

### 5.3 Int64

**Type byte:** `0x04`

The 8 bytes following the type indicator are a **signed 64-bit integer** in little-endian two's complement representation.

```
0x04  b0 b1 b2 b3 b4 b5 b6 b7
      └───────── int64 LE ────────┘
```

**Range:** −9,223,372,036,854,775,808 to 9,223,372,036,854,775,807

**Example** — value `42`:
```
0x04  0x2A 0x00 0x00 0x00 0x00 0x00 0x00 0x00
```

**Example** — value `-1`:
```
0x04  0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF
```

### 5.4 UInt64

**Type byte:** `0x05` — subtype of Int64

The 8 bytes following the type indicator are an **unsigned 64-bit integer** in little-endian byte order. The wire layout is identical to Int64.

```
0x05  b0 b1 b2 b3 b4 b5 b6 b7
      └──────── uint64 LE ───────┘
```

**Range:** 0 to 18,446,744,073,709,551,615

**Example** — value `18446744073709551615` (max uint64):
```
0x05  0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF 0xFF
```

A parser without UInt64 support will parse 0x05 as Int64. Values ≤ 9,223,372,036,854,775,807 (`Int64` max) are preserved correctly; larger values will be misread as negative numbers. In all cases the correct 8 bytes are consumed.

### 5.5 Float64

**Type byte:** `0x08`

The 8 bytes following the type indicator are an **IEEE 754 binary64 (double-precision)** value in little-endian byte order.

```
0x08  b0 b1 b2 b3 b4 b5 b6 b7
      └────── float64 LE ───────┘
```

**Example** — value `3.14`:
```
0x08  0x1F 0x85 0xEB 0x51 0xB8 0x1E 0x09 0x40
```

IEEE 754 special values (NaN, ±Infinity) are permitted by the encoding. Implementations may choose to reject them at the application layer.

### 5.6 DateTime

**Type byte:** `0x09` — subtype of Float64

Encodes a point in time as the **number of milliseconds since the Unix epoch (1970-01-01T00:00:00.000 UTC)**, stored as an IEEE 754 binary64 value in little-endian byte order. The wire layout is identical to Float64.

```
0x09  b0 b1 b2 b3 b4 b5 b6 b7
      └────── float64 LE ───────┘
```

- **Always UTC.** No timezone offset is stored or implied.
- **Negative values** represent instants before the Unix epoch.
- **Fractional milliseconds** may be represented using the fractional part of the double value.
- The double's 53-bit mantissa represents integer millisecond values exactly up to ±2⁵³ ms (~±285,616 years from epoch), sufficient for all practical timestamps.

A parser without DateTime support will parse 0x09 as Float64, preserving the raw numeric value.

### 5.7 Binary

**Type byte:** `0x90`

The type indicator is followed by the payload length in bytes, as a `varuint` (§3.3). The payload follows immediately with no padding or alignment.

```
0x90  [len: varuint]  [payload: len bytes]
```

**Example** — bytes `[0xDE, 0xAD, 0xBE, 0xEF]`:
```
0x90  0x04  0xDE 0xAD 0xBE 0xEF
```

**Example** — 200 bytes (length 200 is `0xC8 0x01`):
```
0x90  0xC8 0x01  [200 bytes]
```

**Empty binary** is valid:
```
0x90  0x00
```

#### 5.7.1 Fixed-length form (legacy)

Drafts 0.3 and earlier wrote the Binary family with a fixed 8-byte length: an **unsigned 64-bit integer** in little-endian byte order.

```
0x10  [len: 8 bytes LE uint64]  [payload: len bytes]
```

Each type in the varuint range 0x90–0xAF has a fixed-length counterpart 0x80 lower, and the two decode **identically**: 0x10 is Binary, 0x11 String, 0x12 Decimal and 0x13 UUID, with exactly the same payload rules as 0x90–0x93. Vector (0x94) has no fixed-length form.

| Fixed length | Varuint length | Type |
|---|---|---|
| 0x10 | 0x90 | Binary |
| 0x11 | 0x91 | String |
| 0x12 | 0x92 | Decimal |
| 0x13 | 0x93 | UUID |
| 0x14–0x3F | 0x94–0xAF | unknown subtypes round down to 0x10 and 0x90 respectively (0x94 is Vector) |

- **Decoders** must accept both forms, in any mix within one document.
- **Encoders** write the varuint form, except when targeting 0.3 (§7.4), when they write the fixed-length form.
- Fixed-length lengths have a single encoding, so there is no minimal-form rule. A length larger than the remaining input is a decode error, as for any length.

**Example** — bytes `[0xDE, 0xAD, 0xBE, 0xEF]` in the fixed-length form:
```
0x10  0x04 0x00 0x00 0x00 0x00 0x00 0x00 0x00  0xDE 0xAD 0xBE 0xEF
```

> **Deprecation:** The fixed-length form exists so that data written by earlier drafts stays readable and so that encoders can still write for parsers that only know 0.3. A future version will remove it. No new types will be assigned in 0x14–0x3F.

### 5.8 String

**Type byte:** `0x91` — subtype of Binary (fixed-length form: `0x11`)

Encodes a Unicode string as a UTF-8 byte sequence. The wire layout is identical to Binary: a `varuint` byte length, followed by the UTF-8-encoded bytes. No null terminator is included.

```
0x91  [len: varuint]  [utf-8 bytes: len bytes]
```

- `len` is the number of **encoded bytes**, not Unicode code points or characters.
- String values must be valid UTF-8. Encoders must not produce invalid UTF-8.
- Decoders must validate UTF-8 and must not silently produce invalid string values in the host language.
- A parser without String support parses 0x91 as Binary, preserving the raw bytes.

**Example** — string `"hello"` (5 bytes: `0x68 0x65 0x6C 0x6C 0x6F`):
```
0x91  0x05  0x68 0x65 0x6C 0x6C 0x6F
```

### 5.9 Decimal

**Type byte:** `0x92` — subtype of Binary (fixed-length form: `0x12`)

Encodes an arbitrary-precision decimal number as a UTF-8 string in canonical form. The wire layout is identical to Binary and String: a `varuint` byte length, followed by the UTF-8 bytes of the canonical string. No null terminator is included.

```
0x92  [len: varuint]  [utf-8 bytes: len bytes]
```

**Canonical form rules:**

1. The decimal separator is always `.` (period). Locale-sensitive separators must not be used.
2. No exponent notation. The value is always expressed in plain decimal form.
3. No trailing zeros after the decimal point.
4. No leading zeros before the decimal point, except a single `0` in the ones place for values with absolute value less than 1 (e.g. `0.5`, not `.5`).
5. Negative zero is normalised to `"0"`.
6. The value zero is always `"0"`.

**Examples:**

| Value | Canonical string |
|-------|-----------------|
| 1 | `"1"` |
| 1.0 | `"1"` |
| 1.50 | `"1.5"` |
| -3.14159 | `"-3.14159"` |
| 0.001 | `"0.001"` |
| 1000000 | `"1000000"` |

**Scale is not preserved.** The values `1`, `1.0`, and `1.00` all encode as `"1"`. Implementations that internally store scale as part of the decimal type (C# `decimal`, Kotlin `BigDecimal`) will not round-trip scale across an encode/decode cycle.

**Canonical production by platform:**

| Platform | Method |
|---|---|
| C# | `value.ToString("G29", CultureInfo.InvariantCulture)`, then strip any trailing `.` |
| Kotlin (JVM) | `value.stripTrailingZeros().toPlainString()` |
| Swift | `value.description` — verify no trailing zeros in output |

**Finite values only.** A Decimal is always a finite number. NaN, signalling NaN and the infinities have no Snowed representation. Encoders must reject them with an encode error rather than write a substitute such as `"0"`.

**Exact values only.** Some platforms' native decimal types have limited precision or range: C# `decimal` holds 28–29 significant digits, and Swift `Decimal` holds 38 digits with a base-10 exponent of −128 to 127. When decoding into such a type, a value that it can't hold exactly is a decode error. It must not be rounded. Implementations whose native decimal type is limited should also provide a decimal type that holds the canonical string, so that any valid value can be read.

**Decoding.** A decoder that exposes Decimal values must reject a payload that is not a decimal number in plain notation: an optional `-`, one or more digits, and optionally a `.` followed by one or more digits. A decoder may accept a payload that is syntactically valid but not canonical (for example `"1.50"`). Encoders must always write the canonical form.


A parser without Decimal support parses `0x92` as Binary — the raw UTF-8 bytes are preserved and remain decodeable as a decimal string. Implementations without a native decimal type should decode `0x92` as `String`.

### 5.10 UUID

**Type byte:** `0x93` — subtype of Binary (fixed-length form: `0x13`)

Encodes a UUID (Universally Unique Identifier, also called GUID) as exactly **16 bytes** in RFC 4122 byte order. The wire layout is identical to Binary with a fixed length of 16.

```
0x93  [len: varuint = 16, the byte 0x10]  [16 bytes RFC 4122]
```

**RFC 4122 byte order** is big-endian throughout: the 16 bytes correspond directly to the canonical `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` string representation read left to right, with hyphens removed.

**Example** — UUID `550e8400-e29b-41d4-a716-446655440000`:
```
0x93
0x10                                      (length = 16)
0x55 0x0e 0x84 0x00 0xe2 0x9b 0x41 0xd4
0xa7 0x16 0x44 0x66 0x55 0x44 0x00 0x00
```

The length field is always `16`. Encoders must always write exactly 16 bytes. Decoders must reject UUID values where the length field is not exactly 16, in either form.

A parser without UUID support parses `0x93` as Binary — the 16 raw bytes are preserved.

> **Platform note:** .NET's `Guid.ToByteArray()` returns a mixed-endian layout that does **not** match RFC 4122. .NET implementations must use `Guid.ToByteArray(bigEndian: true)` (.NET 9+) or perform a manual byte swap. See [platform-limitations.md](platform-limitations.md).

### 5.11 Array

**Type byte:** `0x40`

An ordered sequence of zero or more values. Each element is a complete Snowed value beginning with its own type indicator byte. The sequence is terminated by a Sentinel byte (`0xFF`).

```
0x40  [value₁] [value₂] ... [valueₙ]  0xFF
```

- Elements may be of any Snowed type, including nested Arrays and Objects.
- Mixed element types are permitted.
- No element count is encoded; parsers read elements until the Sentinel.

**Empty array:**
```
0x40  0xFF
```

**Example** — array `[true, 42]`:
```
0x40
  0x03                                          (Boolean True)
  0x04 0x2A 0x00 0x00 0x00 0x00 0x00 0x00 0x00  (Int64: 42)
0xFF
```

### 5.11.1 Key-Value Array

**Type byte:** `0x41` — subtype of Array

A map: a dictionary, hash map or similar collection of key/value entries. The layout is an Array (§5.11) whose elements are **pair Objects**. Each pair has exactly two keys: `k` holds the map key and `v` holds the map value.

```
0x41  [pair₁] [pair₂] ... [pairₙ]  0xFF

pair = 0x80  0x01 'k' [key value]  0x01 'v' [value]  0x00
```

**Maps and records.** An Object (§5.12) is a **record**: a struct, class or data class whose fields are known by name. A Key-Value Array is a **map**, whose keys are data. Encoders write every map as a Key-Value Array, whatever its key type, including String keys. Encoders write records as Objects.

Map keys are data, not field names, so they keep their own type and exact value:
- Int64 key `1` stays Int64 rather than becoming the string `"1"`.
- A String key is a value, so it is not normalized (§6.1 doesn't apply) and has no 255-byte limit.

*Exception:* a language whose native map type is also its usual record type, such as a Python `dict`, may write a map whose keys are all exactly of the platform's string type as an Object. See [platform-limitations.md](platform-limitations.md).

**Pair Objects.**
- Every element must be an Object with exactly the two keys `k` and `v`. A non-Object element, a missing `k` or `v`, or any other key is a decode error.
- Encoders write `k` before `v`. Decoders accept either order.
- A key may be any Snowed value, including an Array or Object. Keys in one Key-Value Array may have different types.

**Duplicate keys are an error.** An encoder writes from a map, so its keys are distinct. A decoder that finds two pairs with equal keys must fail; unlike Object keys (§5.12), this is not implementation-defined.
- **Dynamic decoders** compare keys by Snowed type and value: Arrays and Objects compare element by element. Float64 and DateTime compare by bit pattern. Decimal compares by canonical string. Object keys inside a key compare after NFC normalization.
- **Typed decoders** must also fail when the target map already contains a decoded key by the platform's own equality. For example, Float64 `0.0` and `-0.0` are different keys on the wire but the same key in a Swift `Dictionary`.

**Reading the other form.** Decoders are lenient between the two forms, so data written as either can be read:
- A **map** decoder also accepts an Object. Each object key is read as a String key value, so this works for maps whose key type can be decoded from a String. An empty Object is an empty map of any key type.
- A **record** decoder also accepts a Key-Value Array whose keys are all Strings. Each key is normalized to NFC (§6.1) and matched to field names. Two keys equal after normalization are a decode error. A key that isn't a String is a decode error.

**Empty map:** `0x41 0xFF`.

**Nesting depth.** Pair Objects count toward the nesting depth (§7.2): a value inside a Key-Value Array at depth *d* is at depth *d* + 2.

**Dynamic values.** Dynamic value types keep a Key-Value Array distinct from an Array, as an ordered list of key/value pairs, so that re-encoding writes `0x41` again.

**Forward compatibility.** A parser without Key-Value Array support reads `0x41` as an Array of two-key Objects. Nothing is lost.

**Example** — the map `{1: "one", 2: "two"}` with Int64 keys:
```
0x41
  0x80  0x01 'k'  0x04 0x01 0x00 0x00 0x00 0x00 0x00 0x00 0x00     (k: Int64 1)
        0x01 'v'  0x91 0x03 'o' 'n' 'e'                              (v: String "one")
  0x00
  0x80  0x01 'k'  0x04 0x02 0x00 0x00 0x00 0x00 0x00 0x00 0x00     (k: Int64 2)
        0x01 'v'  0x91 0x03 't' 'w' 'o'                              (v: String "two")
  0x00
0xFF
```

### 5.12 Object

**Type byte:** `0x80`

An associative collection of key-value pairs. Keys use a compact string encoding (see §6). Values are complete Snowed values of any type. Key-value pairs are encoded sequentially and the object ends at the first of either:

1. A **zero-length key** — a key length byte of `0x00` in key position.
2. A **Sentinel** — a type indicator byte of `0xFF` encountered in value position (after a valid key has been read). The key preceding the Sentinel has no associated value and must be discarded.

```
0x80  [key₁] [value₁] [key₂] [value₂] ...  [terminator]
```

- Values may be of any Snowed type, including nested Objects and Arrays.
- Mixed value types are permitted.
- Key ordering is not significant. Implementations may return keys in any order.
- **Duplicate keys:** behavior is implementation-defined. Implementations must document whether they use first or last occurrence. Encoders should not produce duplicate keys.
- **Keys that collide only after Unicode normalization** are an error, not duplicates (§6.1).

**Empty object:**
```
0x80  0x00
```

**Example** — object `{"x": 1}`:
```
0x80
  0x01 0x78                                    (key: "x", length 1)
  0x04 0x01 0x00 0x00 0x00 0x00 0x00 0x00 0x00  (value: Int64 1)
0x00                                            (zero-length key: end of object)
```

### 5.13 Sentinel

**Type byte:** `0xFF`

A single-byte structural marker used exclusively to terminate Arrays (§5.11) and Objects in value position (§5.12). The Sentinel is not a value type. It must not appear as a standalone root value, as a storable element within an Array, or as a storable value within an Object.

### 5.14 Vector

**Type byte:** `0x94` — subtype of Binary

> **Draft.** The Vector element types (0xE0–0xEF) and the mappings to each language's native types will be settled before 0.4 is released.

A packed sequence of fixed-width scalars that all have the same type. The type is written once, so elements carry no type byte of their own, and elements narrower than a byte are bit-packed.

```
0x94  [byte_length: varuint]  [element_type: 1 byte]  [element_count: varuint]  [elements]
```

- `byte_length` is the number of bytes that follow it: the element type, the element count and the elements. It's the Binary length, so a parser without Vector support reads the whole Vector as Binary (§4.4).
- `element_type` is the type byte of the elements. It must be a **fixed-width scalar type**:
  - Int64 (0x04), UInt64 (0x05), Float64 (0x08) and DateTime (0x09), each 64 bits wide. Unknown bytes in 0x06–0x07 and 0x0A–0x0F are 64-bit elements of their base type, rounded down as in §4.4.
  - A Vector element type, 0xE0–0xEF (§4.5). None are defined yet.

  Any other byte is a decode error: Null, Booleans, the Binary families, Array, Key-Value Array, Object, reserved bytes, the Document Header and the Sentinel. Variable-length and structured values can never be Vector elements.
- `element_count` is the number of elements, as a minimal `varuint` (§3.3). It's needed because the byte length alone can't say how many elements narrower than a byte the last byte holds.
- `elements` are the packed element values.

**Packing.** If each element is *w* bits wide, the elements take ⌈count × *w* / 8⌉ bytes.
- **Whole bytes** (*w* a multiple of 8): elements follow one another, each in little-endian byte order, exactly as its standalone payload would be written (§5.3–5.6).
- **Narrower than a byte, or not a multiple of 8:** the elements form one bit stream, least significant bit first. Element *i* occupies bits *i·w* to *i·w + w − 1*, where bit *k* of the stream is bit *k* mod 8 of byte ⌊*k* / 8⌋. An element may cross a byte boundary.
- The unused high bits of the last byte must be zero.

**Decoding.**
- When the decoder knows the element type, `byte_length` must equal exactly 1 + the size of the `element_count` varuint + ⌈count × *w* / 8⌉. Each of these is a decode error:
  - leftover bytes after the last element, or too few bytes for `element_count` elements;
  - any non-zero padding bit in the last byte;
  - a count whose size computation overflows.
- When the element type is in 0xE0–0xEF but the decoder doesn't know it, it can't know the width. The decoder returns the Vector as Binary holding the bytes after `byte_length`, as a parser without Vector support would.
- Dynamic value types keep a Vector distinct from an Array, with its element type, so that re-encoding writes 0x94 again.
- A Vector is a scalar for nesting depth (§7.2).

**Empty vector:** `0x94 0x02 [element_type] 0x00`.

**Example** — Float64 vector `[1.0, 2.5]`:
```
0x94
0x12                                     (byte_length = 18: 1 + 1 + 16)
0x08                                     (element_type: Float64)
0x02                                     (element_count = 2)
0x00 0x00 0x00 0x00 0x00 0x00 0xF0 0x3F  (1.0)
0x00 0x00 0x00 0x00 0x00 0x00 0x04 0x40  (2.5)
```

A Vector has no fixed-length form. Encoders targeting 0.3 (§7.4) must fail with an encode error rather than write one.

---

## 6. Object Key Encoding

Object keys use a compact encoding distinct from the general Binary/String encoding in §5.7–5.8.

```
[length: 1 byte unsigned]  [utf-8 bytes: length bytes]
```

- `length` is a single unsigned byte (0–255) indicating the number of UTF-8-encoded bytes in the key name.
- A `length` of `0x00` terminates the object (see §5.12). No key bytes follow.
- A `length` of `0xFF` (255) is valid and indicates a 255-byte key. The Sentinel (also `0xFF`) can only appear where a **value type byte** is expected, not where a key length byte is expected; there is no ambiguity.
- Keys must be valid UTF-8.
- **Key length:** 1 to 255 bytes (UTF-8 encoded).
- **The empty key cannot be represented.** Its length byte (`0x00`) is the object terminator. Encoders must reject an empty key with an encode error rather than write it, because the output would end the object early and the remaining bytes would be misparsed.

### 6.1 Key Normalization

Object keys are compared in Unicode **Normalization Form C** (NFC). Without this, a key typed as `é` (U+00E9) and one typed as `e` + U+0301 would be different keys on one platform and the same key on another, and a value could be silently lost.

- **Encoders** must convert each key to NFC before writing it. The 1–255 byte limit applies to the normalized UTF-8 bytes. Normalization can change the length.
- **Decoders** must convert each key to NFC before exposing it to application code or matching it against field names. A key whose NFC form is longer than 255 bytes is a decode error, so that every decoded key can be encoded again.
- **Collisions are errors.** If two keys in the same object are different byte sequences but equal after normalization, the encoder or decoder must fail with an encode or decode error. Neither key may be discarded. Keys that are identical before normalization are duplicates and follow §5.12 instead.
- **String values are not normalized.** Only object keys are.

A key that is entirely ASCII is already in NFC, so implementations can skip normalization for it.

> **Rationale:** Object keys are always strings. A single-byte length lets `0x00` terminate the object and keeps keys to a bounded size. Keys don't use the `varuint` length of the Binary family.

---

## 7. Document Structure

A Snowed document is a **single encoded value** of any type, normally preceded by a **Document Header** that names the format revision it was written in (§7.3). There are no magic bytes. A document without a header starts with the type indicator byte of the root value.

**Any type** may be the root value, including Null, scalars, Arrays, and Objects.

When decoding a complete buffer (as opposed to reading from a stream, §7.1), a decoder must fail if any bytes remain after the root value.

### 7.1 Streaming

When reading from a stream, a parser reads and returns exactly one complete root value, together with any Document Header before it (§7.3). The parser must not consume any bytes beyond the end of that root value. When a stream carries several values, each may have its own header. The caller is responsible for reading subsequent values from the stream when the stream carries more than one.

### 7.2 Nesting Depth

Decoders should enforce a maximum nesting depth for Arrays and Objects, so that a hostile document cannot exhaust the stack. The recommended default is **64**, counting the root value as depth 1. Scalars don't count. Exceeding the limit is a decode error. Implementations should let callers change the limit.

Encoders must enforce the same limit, with the same default. Exceeding it is an encode error. An encoder therefore never writes a document that a decoder using the default limit would reject.

### 7.3 Document Header

The Document Header names the **format revision** a document was written in. It's intended above all for data at rest, such as files, database columns and caches, that can outlive the code that wrote it.

```
0xFE  [revision: varuint]
```

The header is 2 bytes for any revision below 128. It's metadata, not a value, and it may appear only once: immediately before the root value.

| Revision | Format |
|---|---|
| 0 | Not assigned |
| 1 | 0.4: varuint Binary family (0x90–0xAF), Vector, reserved bytes, Document Header |

Drafts 0.3 and earlier have no revision and never carry a header. The revision increases with each release that changes what encoders write.

**Encoders.**
- By default, an encoder writes one header at the start of the document, immediately before the root value, with the revision of the format it writes.
- It omits the header when the caller suppresses it, or when targeting 0.3 (§7.4).
- Encoders never write a header anywhere else.

**Decoders.**
- At the start of a document, a decoder that reads 0xFE reads the `revision` that follows, then reads the root value.
- 0xFE **anywhere else** a value is expected is a decode error (§4.5). That includes:
  - a second header straight after the first one;
  - Array elements;
  - Object values;
  - Key-Value Array pairs, keys and values.

  In Object key-length position, 0xFE is a key length (§6), not a header.
- `revision` must be a well-formed minimal `varuint` (§3.3), or it's a decode error. Its **value** is never an error: decoding is best effort, and a decoder parses the same way whatever revision a header names, including 0 and revisions newer than it knows. Unknown type bytes are handled as usual (§4.4, §4.5).
- A header must be followed by a root value. A header at the end of the input is a decode error.
- The header doesn't count toward nesting depth (§7.2).
- Decoders may let the caller read the header's revision, or learn that there was none.

> **Rationale:** Decoders read every revision's data, including 0.3 data without a header (§5.7.1), so the header never needs to change how a document is parsed. It tells a reader what wrote the data. That's useful for diagnostics, and for deciding whether stored data should be rewritten. It's allowed only before the root value: inside a document, a decoder would have to tell whether a header belongs to the value after it or starts something new, which is easy to get wrong.

### 7.4 Encoding Targets

An encoder can write for an earlier version of this specification, so that its output can be read by parsers that only know that version. Encoders should provide an option to choose the target.

| Target | Binary family | Vector | Document Header |
|---|---|---|---|
| **0.4** (default) | varuint form, 0x90–0x93 | 0x94 | Written, revision 1, unless suppressed |
| **0.3** | fixed-length form, 0x10–0x13 (§5.7.1) | Encode error | Never written |

Every other type is written identically for both targets.

- A target the encoder doesn't support, or a value that isn't a known version, is an error. It is reported when the option is set if the platform allows, otherwise at encode time. It must never silently fall back to another target.
- **Suppressing the header** is a separate option. It only matters for target 0.4, since 0.3 never has a header.

> **Note:** Target 0.3 exists for gradual upgrades. Parsers for 0.3 and earlier misread data written for 0.4 (§4.4), so writers should keep targeting 0.3 until every reader has been upgraded.

---

## 8. Conformance

A conformant Snowed implementation must:

1. Correctly encode and decode all types defined in §4.2, including writing maps as Key-Value Arrays and records as Objects (§5.11.1).
2. Use **little-endian** byte order for all fixed-width multi-byte values: Int64, UInt64, Float64, DateTime, and fixed-length Binary-family lengths (§5.7.1).
3. Write varuint Binary-family lengths as minimal `varuint`s, and reject non-minimal, overflowing or truncated `varuint`s when decoding (§3.3).
4. Decode both Binary-family forms, fixed-length (0x10–0x3F) and varuint (0x90–0xAF), identically (§5.7.1).
5. When encountering an **unknown type indicator byte** below 0xB0, round down to the nearest base type per §4.4 and parse using that base type's layout. Fail on **reserved** and **Vector element type** bytes wherever a value is expected (§4.5).
6. Accept a **Document Header** before the root value, whatever revision it names, and fail on 0xFE anywhere else a value is expected (§7.3).
7. Encode for target 0.4 by default, writing a Document Header unless asked not to, and support target 0.3 (§7.4).
8. Handle **both** object termination conditions: a zero-length key in key position, and a Sentinel in value position.
9. Validate that **String values** (0x91 and 0x11) and **object key bytes** are valid UTF-8 before exposing them to application code.
10. Normalize **object keys** to NFC when encoding and decoding, and fail on keys that collide after normalization (§6.1).
11. Accept documents with or without a Document Header.
12. Have **no runtime dependencies** beyond the host language's standard library, with one exception: where the standard library has no Unicode normalization (§6.1), an implementation may depend on its platform's established normalization package. See [platform-limitations.md](platform-limitations.md).

---

## Appendix A: Type Byte Quick Reference

```
0x00        Null
0x01        (unknown — Null range, parse as Null)
0x02        Boolean False
0x03        Boolean True
0x04        Int64
0x05        UInt64
0x06–0x07   (unknown — Int64 range, parse as Int64)
0x08        Float64
0x09        DateTime
0x0A–0x0F   (unknown — Float64 range, parse as Float64)
0x10        Binary, fixed length (legacy)
0x11        String, fixed length (legacy)
0x12        Decimal, fixed length (legacy)
0x13        UUID, fixed length (legacy)
0x14–0x3F   (unknown — fixed-length Binary range, parse as Binary; no new assignments)
0x40        Array
0x41        Key-Value Array
0x42–0x7F   (unknown — Array range, parse as Array)
0x80        Object
0x81–0x8F   (unknown — Object range, parse as Object)
0x90        Binary
0x91        String
0x92        Decimal
0x93        UUID
0x94        Vector
0x95–0xAF   (unknown — Binary range, parse as Binary)
0xB0–0xDF   (reserved — decode error, §4.5)
0xE0–0xEF   (Vector element types — valid only inside a Vector, §4.5)
0xF0–0xFD   (reserved — decode error, §4.5)
0xFE        Document Header (before the root value only; decode error elsewhere, §7.3)
0xFF        Sentinel
```

---

## Appendix B: Wire Format Summary

| Type     | Total bytes         | Layout |
|----------|---------------------|--------|
| Null     | 1                   | `[TY]` |
| Bool     | 1                   | `[TY]` |
| Int64    | 9                   | `[TY][i0][i1][i2][i3][i4][i5][i6][i7]` |
| UInt64   | 9                   | `[TY][i0][i1][i2][i3][i4][i5][i6][i7]` |
| Float64  | 9                   | `[TY][f0][f1][f2][f3][f4][f5][f6][f7]` |
| DateTime | 9                   | `[TY][f0][f1][f2][f3][f4][f5][f6][f7]` |
| Binary   | 1 + V + N           | `[0x90][len varuint][payload]` |
| String   | 1 + V + N           | `[0x91][len varuint][utf-8 bytes]` |
| Decimal  | 1 + V + N           | `[0x92][len varuint][utf-8 bytes]` |
| UUID     | 18                  | `[0x93][0x10][16 bytes RFC 4122]` |
| Vector   | 1 + V + L           | `[0x94][byte_length varuint][element_type][element_count varuint][elements]` |
| Binary-family, fixed length (legacy) | 9 + N | `[0x10–0x13][l0..l7][payload]` |
| Array    | 2 + Σ(elements)     | `[TY][elem]...[0xFF]` |
| Key-Value Array | 2 + Σ(pairs) | `[0x41][0x80 0x01 'k' key 0x01 'v' value 0x00]...[0xFF]` |
| Object   | 2 + Σ(key+value)    | `[TY][klen][kbytes][value]...[0x00]` |
| Sentinel | 1                   | `[0xFF]` |
| Document Header | 1 + V (2 for revision < 128) | `[0xFE][revision varuint]`, before the root value only |

`[TY]` is the type indicator byte. `V` is the size of a `varuint` (§3.3): 1 byte for values ≤ 127, 2 bytes for values ≤ 16,383, up to 10 bytes. `l0..l7` is an unsigned 64-bit little-endian length. `L` is a Vector's `byte_length`.
