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
container is depth 1 and scalars don't count). Because the encoder enforces the
same limit, it never writes data that a default decoder can't read. Raise the
limit on both sides together:

```swift
let encoder = SnowedEncoder()
encoder.maxDepth = 128
let decoder = SnowedDecoder()
decoder.maxDepth = 128
```

### Encoding target and Document Header

By default the encoder writes format 0.4: a 2-byte Document Header (`FE 01`,
spec §7.3) before the root value, and Binary, String, Decimal and UUID with
minimal varuint lengths (0x90–0x93). Parsers for 0.3 and earlier can't read
that, so keep writing format 0.3 until every reader has been upgraded:

```swift
let encoder = SnowedEncoder()
encoder.target = .v0_3                  // 0x10–0x13 with 8-byte lengths, never a header
// encoder.target = SnowedEncoder.Target(rawValue: "0.3")!   // nil for an unknown version

let compact = SnowedEncoder()
compact.suppressDocumentHeader = true   // target 0.4 without the FE 01 prefix
```

| Option | Default | Values |
|---|---|---|
| `target` | `.v0_4` | `.v0_4` (`"0.4"`), `.v0_3` (`"0.3"`) |
| `suppressDocumentHeader` | `false` | Only affects target 0.4; 0.3 never has a header |

The encoder writes the header once per `encode` call, at the root. `Encodable`
conformances only build values; they never write bytes, so nested values can't
add a second header. (A `Data` holding another Snowed document is an opaque
Binary payload.)

The decoder needs no options: it reads both Binary forms, in any mix, and
documents with or without a header, whatever revision the header names. To see
which revision wrote a document (for instance, to decide whether stored data
should be rewritten):

```swift
let revision = try SnowedDecoder().documentRevision(of: data)   // 1 for 0.4; nil without a header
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
- `Decimal` encodes as Snowed Decimal (0x92, or 0x12 for target 0.3) via canonical string; scale is not preserved across round-trips. `Decimal.nan` can't be encoded (an `EncodingError`).
- `Decimal` holds 38 significant digits (exponent −128 to 127). Decoding a value it can't hold exactly, e.g. a 50-digit `BigDecimal` from Kotlin, is a `DecodingError`, never silent rounding. Declare the property as `SnowedDecimal` to accept any value; it keeps the canonical string (`.value`) and converts with `.decimalValue` (`nil` when inexact). `SnowedValue.decimal` holds a `SnowedDecimal`.
- `Dictionary` values of any key type, including `String`, are written as Key-Value Arrays (0x41, spec §5.11.1), not through `Dictionary`'s own `Codable` conformance (which writes an object for `String`/`Int` keys and a flat `[k, v, k, v]` array otherwise). Keys keep their type: `[Int: V]` key `1` is Int64 `1`. Entries are sorted by encoded key, so output is stable. Structs and classes are records, written as Objects (0x80). A `Dictionary` also reads an Object (keys as Strings), and a struct also reads a Key-Value Array with String keys. Two keys that differ on the wire but are equal as Swift keys (e.g. `0.0` and `-0.0`, or NFC and NFD forms of a String) are a `DecodingError`. `SnowedValue.keyValueArray` holds the pairs.
- Object keys are written in Unicode NFC and normalized to NFC when read (spec §6.1). Swift's `String` equality already treats NFC and NFD forms as equal, so two keys that differ only in normalization are an error in both directions, never merged.
- `Float` values are widened to `Double` on encode.
- Binary, String, Decimal and UUID have two wire forms that decode identically (spec §5.7.1): 0x90–0x93 with a minimal unsigned LEB128 varuint length (spec §3.3), written by default, and 0x10–0x13 with an 8-byte little-endian length, written for target 0.3. A padded, overflowing or truncated varuint is a `DecodingError`, as is a length longer than the remaining input or `Int.max`. Unknown subtypes 0x14–0x3F and 0x94–0xAF read as Binary; 0x94 (Vector, still a draft) is not implemented yet and reads as Binary too.
- Object is 0x80–0x8F only. Reserved bytes (0xB0–0xDF, 0xF0–0xFD) and Vector element types (0xE0–0xEF) are a `DecodingError` wherever a value is expected, including in a field a `Decodable` type doesn't declare: the whole document is parsed before decoding, so nothing is skipped unread. 0xFE (Document Header) is accepted only before the root value. In key-length position, 0x90–0xFF are ordinary key lengths.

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
