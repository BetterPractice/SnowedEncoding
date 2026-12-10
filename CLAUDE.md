# Snowed Encoding — Project Guide

## What is Snowed?

Snowed is a custom binary serialization format. Self-describing (no external schema), logically similar to JSON, optimized for nested structures with binary blob payloads and a native DateTime type. Wire format is little-endian throughout; the current Binary family (0x90–0xAF) uses ULEB128 lengths. Decoders read 0.3 data unchanged, and encoders can target 0.3.

## Approach

When adding new features or types, prefer writing spec/documentation first, then implement.

## Spec

- `spec/snowed-spec.md` — canonical wire format spec (v0.4.0-draft)
- `spec/platform-limitations.md` — per-platform notes (integer sizes, UUID byte order, decimal support, etc.)

## Type System

Base types define the parsing layout. Unknown type bytes below 0xB0 round down to the nearest **base type** — not the nearest known type. Example: 0x0A → Float64 (0x08), not DateTime (0x09). Bytes 0xB0–0xFD never round down (§4.5).

| Byte | Type | Notes |
|------|------|-------|
| 0x00 | Null | |
| 0x02 | BoolFalse | Int64 subtype |
| 0x03 | BoolTrue | Int64 subtype |
| 0x04 | Int64 | Base type |
| 0x05 | UInt64 | Int64 subtype — older parsers read large values as negative signed (acceptable) |
| 0x08 | Float64 | Base type |
| 0x09 | DateTime | Float64 subtype — ms since Unix epoch UTC |
| 0x10–0x13 | Binary / String / Decimal / UUID, fixed length (legacy) | The 0.3 layout: 8-byte LE length. Decodes identically to its 0x90-series twin (§5.7.1). Encoders write it only when targeting 0.3. Deprecated; 0x14–0x3F round down to 0x10 and get no new assignments |
| 0x40 | Array | Base type — terminated by Sentinel (0xFF) |
| 0x41 | Key-Value Array | Array subtype — maps: elements are `{k, v}` pair Objects; keys keep their type; duplicate keys are a decode error. Every map/dictionary is written as this (Python: only non-`str`-keyed dicts and `snowed.Map`) |
| 0x80 | Object | Base type (range 0x80–0x8F) — records (structs/classes); terminated by zero-length key or Sentinel in value position. Map decoders also read Objects; record decoders also read String-keyed Key-Value Arrays |
| 0x90 | Binary | Base type (range 0x90–0xAF) — ULEB128 (`varuint`) length prefix; minimal form only, non-minimal/overflow/truncated is a decode error (§3.3) |
| 0x91 | String | Binary subtype — UTF-8 |
| 0x92 | Decimal | Binary subtype — canonical UTF-8 string, no trailing zeros, no exponent, negative zero → "0"; finite only (NaN/Infinity are encode errors); decoding into a limited native type (Swift `Decimal`, C# `decimal`) fails rather than rounds |
| 0x93 | UUID | Binary subtype — length byte 0x10 + 16 bytes, RFC 4122 byte order (big-endian throughout) |
| 0x94 | Vector | Binary subtype — `[0x94][byte_length varuint][element_type][element_count varuint][packed elements]`; fixed-width scalar elements only (0x04–0x0F, or 0xE0–0xEF); sub-byte elements bit-packed LSB first; strict: byte_length must match the count exactly, padding bits zero; no fixed-length form (encode error for target 0.3). **Draft**: element types and language mappings TBD before 0.4 (§5.14) |
| 0xB0–0xDF, 0xF0–0xFD | Reserved | Decode error wherever a value is expected; encoders never write them (§4.5) |
| 0xE0–0xEF | Vector element types | Valid only as a Vector's `element_type`; decode error as a value; none defined yet (§4.5) |
| 0xFE | Document Header | `0xFE [revision varuint]`, metadata not a value. Encoders write one at the root by default (revision 1 = 0.4); omitted when suppressed or targeting 0.3. Valid only immediately before the root value; 0xFE anywhere else a value is expected is a decode error. Any revision accepted — best effort, no override (§7.3) |
| 0xFF | Sentinel | Only appears in value position; 0xFF in key-length position = valid 255-byte key (likewise any 0x90–0xFE there is just a key length) |

## Encoding Targets

Encoders take a target version (§7.4): **0.4** (default) writes the 0x90 series, Vector and a Document Header (unless suppressed); **0.3** writes the 0x10 series, no header, and a Vector is an encode error. An unknown or unsupported target is an error, never a silent fallback.

## Object Key Encoding

1-byte length prefix + UTF-8 bytes. Keys are 1–255 UTF-8 bytes. Length 0x00 terminates the object, so encoders must reject an empty key (§6).

Keys are Unicode **NFC** on the wire and when matched (§6.1): encoders normalize, decoders normalize, and two keys that differ only before normalization are an error (never merged). ASCII keys skip normalization. Go (`golang.org/x/text/unicode/norm`) and Rust (`unicode-normalization`, default feature) have sanctioned dependencies for this only.

## Platform-Specific Gotchas

- **.NET `Guid`**: mixed-endian layout — must manually reverse bytes 0–3, 4–5, 6–7 to get RFC 4122 order
- **Swift `UUID`**: stores RFC 4122 natively, no swap needed

## Implementations

| Language | Status | Notes |
|----------|--------|-------|
| Swift | Complete | Uses `Codable` |
| C# | Complete | `Snowed` (core) + `Snowed.AspNetCore` (ASP.NET Core formatters) |
| Go | Complete | Standard library + `golang.org/x/text` (NFC keys only); `Marshal`/`Unmarshal` + streaming `Encoder`/`Decoder`; `snowed` struct tags |
| Python | Complete | No dependencies; `dumps`/`loads` + streaming; `SnowedUInt64` wrapper; `Annotated[int, snowed.uint64]` for dataclass fields |
| Kotlin | Complete | KMP; `kotlinx.serialization`; JVM streaming + UUID/BigDecimal/Instant extensions |
| Rust | Complete | `no_std + alloc`; encode/decode/serde complete |

## Running Tests

```bash
# Swift
swift test   # from repo root (Package.swift lives there)

# C#
cd implementations/csharp && dotnet test

# Rust
cd implementations/rust && cargo test --features serde

# Kotlin
cd implementations/kotlin && ./gradlew jvmTest

# Go
cd implementations/go && go test ./snowed

# Python
cd implementations/python && python3 -m venv .venv && .venv/bin/pip install pytest -q && .venv/bin/pytest
```

## Conformance Vectors

- `tests/conformance/vectors/*.json` — shared vectors every implementation's test suite runs (format in `tests/conformance/README.md`)
- Generated by `python3 tests/conformance/generate_vectors.py` — edit the script, regenerate, commit both; never hand-edit the JSON
- CI (`.github/workflows/ci.yml`) runs every implementation's tests, so a vector change is checked everywhere
- `tests/interop/song.json` — typed fixtures captured from the Swift and Kotlin typed encoders; each side pins its own bytes and decodes the other's (see `tests/interop/README.md`)

## Implementation Notes

### Swift
- Tests use **Swift Testing** (`@Suite`, `@Test`, `#expect`) — not XCTest
- `SnowedValue` enum is not `@frozen` — use `@unknown default` in exhaustive switches
- `SnowedDecimal` (string-backed) holds any decimal; `SnowedValue.decimal` uses it. Foundation `Decimal` (38 digits) throws on inexact decode
- `SnowedEncoder.target` (`.v0_4` default / `.v0_3`) and `suppressDocumentHeader`; `SnowedDecoder.documentRevision(of:)` reads the root header. Type-byte dispatch is `_SnowedParser.parseValue(typeByte:)`; internal callers that encode a sub-value (e.g. map-key identity) must use the internal serializer, not `SnowedEncoder().encode`, or they'd get a header
- Swift `String` equality is canonical equivalence, so NFC/NFD collisions must be detected by comparing raw UTF-8 bytes; keyed encoding containers record collisions in `_SnowedEncodingState` (via `userInfo`) because they commit in `deinit`

### C#
- Reflection-based serializer for v1; source generation is planned for a future version
- `SnowedValue` uses `private protected` constructor to prevent external subclassing
- `InternalsVisibleTo("Snowed.Tests")` is set in `Snowed.csproj`
- `SnowedSerializerOptions.EncodingTarget` (`SnowedEncodingTarget.Version0_4` default / `Version0_3`; undefined values throw at set time) and `SuppressDocumentHeader`; `SnowedSerializer.ReadDocumentRevision(bytes)`. Type-byte classification is `Internal/TypeBytes.Classify`. Only `SnowedWriter.WriteDocument` writes a header. `SnowedSerializerOptions.Default` is shared and mutable

### Python
- No external dependencies; Python 3.10+ (uses structural pattern matching in internals)
- `dumps(obj)` / `loads(data)` + `dump(obj, fp)` / `load(fp)` streaming
- All plain `int` values encode as Int64 (0x04) by default
- `SnowedUInt64(n)` wrapper forces UInt64 (0x05); decoded UInt64 values return as `SnowedUInt64` to preserve round-trip fidelity
- `Annotated[int, snowed.uint64]` on dataclass fields encodes/decodes as UInt64; value is unwrapped to plain `int` on decode
- `bool` is a subclass of `int` in Python — encoder checks `bool` before `int`
- `datetime.datetime` must be timezone-aware; naive datetimes raise `SnowedEncodeError`
- `decimal.Decimal` → Decimal (0x12); canonical form computed via `as_tuple()` to avoid scientific notation
- `uuid.UUID.bytes` is already RFC 4122 order; no byte swap needed
- `SnowedValue` subclasses defined at module level, attached as class attributes (`SnowedValue.Null`, `SnowedValue.Bool`, etc.)
- `loads_dataclass(data, MyClass)` decodes directly into a `@dataclass` instance
- `dumps(obj, *, target=Target.V0_4, header=True)` (`snowed.Target`, or the strings `"0.4"`/`"0.3"`; anything else raises `SnowedEncodeError`); `snowed.header_revision(data)`. Type-byte classification is `snowed/_typebyte.py`
- `load(fp)` is a true stream reader (`SnowedStreamReader`): reads one header + root value and leaves the rest of the stream unread

### Go
- Standard library only, except `golang.org/x/text/unicode/norm` for NFC keys (sanctioned, spec §8)
- `Marshal` / `Unmarshal` + streaming `NewEncoder` / `NewDecoder` (io.Reader/Writer)
- `Marshaler` / `Unmarshaler` interfaces for custom types
- `snowed` struct tag: field rename, `-` to skip, `omitempty`, `decimal`, `uuid`
- `snowed.UUID` type ([16]byte); `ParseUUID` accepts hyphenated and unhyphenated forms
- `time.Time` maps to DateTime (0x09); always encoded/decoded as UTC
- Map/object keys sorted deterministically before writing
- Forward compatibility: unknown subtype bytes round down to base type (per §4.4)
- `Encoder.SetTarget(TargetV04 | TargetV03)` (`ParseTarget("0.4")`), `Encoder.SetSuppressHeader`; `Marshal` uses the defaults. `Decoder.HeaderRevision()` after `Decode`. `Decoder` reads exactly one document per `Decode` (wrap non-`io.ByteReader`s in `bufio.Reader`)
- `Marshaler` output starting with 0xFE is rejected (marshal nested values with the header suppressed); with target 0.3, 0x90-series bytes in it are rejected. `TypeBinary`…`TypeUUID` are 0x90–0x93

### Kotlin
- KMP (Kotlin Multiplatform) — `commonMain` / `commonTest` + `jvmMain` / `jvmTest`; Kotlin 2.4.21, kotlinx-serialization 1.13.0, Gradle 9.9.3 (matches NoteBlock Android)
- `kotlin.time.Instant` → DateTime and `kotlin.uuid.Uuid` → UUID, by recognizing kotlinx's built-in serializers' descriptors (`StdlibTypes.kt`); custom serializers for those types are left alone
- Uses `kotlinx.serialization` (`BinaryFormat`); compiler plugin generates serializers for `@Serializable` classes
- Encoding streams straight to `SnowedWriter` (a `ByteSink`: in-memory buffer, or JVM `OutputStreamSink` that passes ≥8 KB arrays through uncopied); no tree, nothing retained. Decoding parses one value to a `SnowedValue` tree with `SnowedReader`, then `SnowedValueDecoder` reads it. Special-type serializers (`SnowedUuid` etc.) check `encoder is SnowedEncoderFacade` / `decoder is SnowedValueDecoder`
- Streaming encode means a failure mid-value leaves partial bytes in the output; don't add encoder features that need to see a whole object before writing it (key sorting, etc.) without discussing it
- Composite decoders implement `CompositeDecoder` directly, not `AbstractDecoder`: its final `decodeNullableSerializableElement` bypasses overrides
- Interop with Swift: `ULong`/`UInt`/`UShort`/`UByte` → UInt64 (0x05), `ByteArray` → Binary (0x10), integers coerce with range checks, absent nullable → null, `encodeDefaults` defaults to `true`, polymorphism is flat (`{"type": ..., ...fields}`)
- JVM extras (`jvmMain`): `InputStream`/`OutputStream` streaming, `java.util.UUID`, `java.math.BigDecimal`, `java.time.Instant` conversions
- `SnowedFormat { }` DSL builder; configuration: `namingStrategy`, `encodeDefaults`, `explicitNulls`, `coerceInputValues`, `unknownKeys`, `duplicateKeys`, `maxDepth`, `classDiscriminator`, `serializersModule`; `@SnowedName` sets a verbatim key
- `target = EncodingTarget.V0_4 | V0_3` (`EncodingTarget.of("0.3")`) and `writeDocumentHeader` in the builder; `SnowedFormat.documentRevision(bytes)`. Only `SnowedFormat.encodeTo` writes the header (`SnowedWriter.writeDocumentHeader` throws if anything was written first); serializers write through the shared writer and never emit one. Type-byte classification is `SnowedReader.baseType`

### Rust
- `#![no_std]` + `alloc` — compatible with embedded targets (ESP32 via `esp-rs` / ESP-IDF)
- No dependencies except `unicode-normalization` for NFC keys, behind the default `unicode-normalization` feature; without it, non-ASCII keys are errors
- `encode` returns `Result<Vec<u8>, EncodeError>` (empty or over-long keys); `decode` enforces a depth limit (`decode_with_max_depth`, default 64)
- `SnowedValue::Decimal` stores a `String` internally — no arithmetic library needed, matches the wire format directly
- Optional `serde` feature: `features = ["serde"]` — exposes `to_bytes` / `from_bytes` and `Serializer` / `Deserializer`; UUID/DateTime/Decimal use marker tokens (`$snowed::uuid`, etc.)
- Optional `rust_decimal` feature: `features = ["rust_decimal"]` — adds `From<rust_decimal::Decimal>` and `TryFrom<SnowedValue>` conversions
- `EncodeOptions { target: EncodingTarget::V0_4 | V0_3, write_header, max_depth }` via `encode_with_options` / `serde::to_bytes_with_options` / `Serializer::with_options`; `decode_document` and `decode_prefix` return the header revision (`decode_prefix` also the bytes consumed). Type-byte classification is `src/types.rs` (`layout`). `DecodeError` has `ReservedType` and `UnexpectedHeader`
