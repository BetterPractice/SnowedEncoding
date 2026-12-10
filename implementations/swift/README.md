# Snowed — Swift Implementation

Swift implementation of the [Snowed binary encoding format](../../spec/snowed-spec.md).

## Requirements

- Swift 5.9+
- No runtime dependencies beyond Foundation

## Usage

### Codable types

```swift
import Snowed

struct Profile: Codable {
    var name: String
    var score: Int64
    var avatar: Data
    var createdAt: Date
}

let encoder = SnowedEncoder()
let data = try encoder.encode(profile)

let decoder = SnowedDecoder()
let profile = try decoder.decode(Profile.self, from: data)
```

### Arbitrary documents (SnowedValue)

```swift
let decoder = SnowedDecoder()
let value = try decoder.decode(from: data)

if case .object(let obj) = value,
   case .string(let name) = obj["name"] {
    print(name)
}
```

Decoding rejects trailing bytes after the root value. Both directions reject
Arrays/Objects nested more than `maxDepth` levels deep (default 64; the root
container is depth 1 and scalars don't count). An unknown type byte rounds
down to its base type (an unknown Object subtype, 0x81–0x8F, reads as an
Object), except the reserved bytes 0x90–0xFE, which are a `DecodingError`
wherever a value is expected (spec §4.5). Because the encoder enforces the
same limit, it never writes data that a default decoder can't read. Raise the
limit on both sides together:

```swift
let encoder = SnowedEncoder()
encoder.maxDepth = 128
let decoder = SnowedDecoder()
decoder.maxDepth = 128
```

Use `@unknown default` when switching over `SnowedValue` cases to remain
forward-compatible with future type additions:

```swift
switch value {
case .null:         print("null")
case .string(let s): print(s)
// ... other cases ...
@unknown default:   print("unknown future type")
}
```

## Platform limitations

See [../../spec/platform-limitations.md](../../spec/platform-limitations.md) for the full list. Key points:

- `Date`, `Data`, `Decimal` and `UUID` always use the native Snowed types (DateTime, Binary, Decimal, UUID), including when one is the root value, not their own `Codable` forms.
- `Decimal` encodes as Snowed Decimal (0x12) via canonical string; scale is not preserved across round-trips. `Decimal.nan` can't be encoded (an `EncodingError`).
- `Decimal` holds 38 significant digits (exponent −128 to 127). Decoding a value it can't hold exactly, e.g. a 50-digit `BigDecimal` from Kotlin, is a `DecodingError`, never silent rounding. Declare the property as `SnowedDecimal` to accept any value; it keeps the canonical string (`.value`) and converts with `.decimalValue` (`nil` when inexact). `SnowedValue.decimal` holds a `SnowedDecimal`.
- `Dictionary` values of any key type, including `String`, are written as Key-Value Arrays (0x41, spec §5.11.1), not through `Dictionary`'s own `Codable` conformance (which writes an object for `String`/`Int` keys and a flat `[k, v, k, v]` array otherwise). Keys keep their type: `[Int: V]` key `1` is Int64 `1`. Entries are sorted by encoded key, so output is stable. Structs and classes are records, written as Objects (0x80). A `Dictionary` also reads an Object (keys as Strings), and a struct also reads a Key-Value Array with String keys. Two keys that differ on the wire but are equal as Swift keys (e.g. `0.0` and `-0.0`, or NFC and NFD forms of a String) are a `DecodingError`. `SnowedValue.keyValueArray` holds the pairs.
- Object keys are written in Unicode NFC and normalized to NFC when read (spec §6.1). Swift's `String` equality already treats NFC and NFD forms as equal, so two keys that differ only in normalization are an error in both directions, never merged.
- `Float` values are widened to `Double` on encode.
- Binary, String, Decimal and UUID lengths are minimal unsigned LEB128 varuints (spec §3.3). A padded, overflowing or truncated length is a `DecodingError`, as is a length longer than the remaining input or `Int.max`.

## Future work

- **Async streaming API:** An interface accepting `AsyncSequence<UInt8>` and
  emitting `AsyncSequence<SnowedValue>` is planned for a future version. This
  will suit the primary streaming/network use case without requiring the entire
  document to be buffered into `Data` first. The current `Data`-based API will
  remain unchanged alongside it.

## Running tests

The `Package.swift` manifest lives at the repository root, so run tests from there:

```sh
swift test
```
