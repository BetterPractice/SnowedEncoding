# Typed interop fixtures

The conformance vectors (`tests/conformance/`) check the wire format through each implementation's dynamic value type. They can't catch bugs in the typed layers (Swift `Codable`, kotlinx.serialization, serde, and so on), where implementations choose which wire type a native type maps to.

These fixtures pin the bytes that each **typed** encoder writes for the same record, and every participating implementation decodes the other implementations' bytes into its own native model.

`song.json` describes the record in `song` (and `rating` per fixture). It covers UInt32 → UInt64 (0x05), `Data`/`ByteArray` → Binary (0x10), `Date` → DateTime (0x09), `Decimal` → Decimal (0x12), `UUID` → UUID (0x13), an enum as a String, a Boolean with a default, an Int-keyed and a String-keyed map → Key-Value Array (0x41), and three forms of an optional:

| Fixture | Writer | Target | `rating` |
|---|---|---|---|
| `swift_rating_nil` | Swift | 0.4 | key omitted (Swift's `encodeIfPresent`) |
| `swift_rating_nil_v03` | Swift | 0.3 | key omitted |
| `kotlin_rating_4` | Kotlin | 0.4 | Int64 4 |
| `kotlin_rating_4_v03` | Kotlin | 0.3 | Int64 4 |
| `kotlin_rating_null` | Kotlin | 0.4 | explicit Null |
| `kotlin_rating_null_v03` | Kotlin | 0.3 | explicit Null |

`target` is the encoding target the writer used (spec §7.4), with every other option at its default. Target 0.4 output starts with a Document Header (`FE 01`) and uses the varuint Binary family (0x90–0x93). Target 0.3 output has no header and uses the fixed-length family (0x10–0x13); its bytes are the ones the 0.3 encoders wrote.

Key order differs between writers: Swift sorts record keys and map entries (by encoded key), Kotlin uses declaration and insertion order. That's allowed by §5.11.1 and §5.12.

## Tests

| Implementation | Test | Checks |
|---|---|---|
| Swift | `implementations/swift/Tests/SnowedTests/InteropFixtureTests.swift` | its encoder, at each fixture's target, still writes `swift_*`; decodes every fixture |
| Kotlin | `implementations/kotlin/src/jvmTest/kotlin/io/snowed/InteropFixtureTest.kt` | its encoder, at each fixture's target, still writes `kotlin_*`; decodes every fixture |

## Changing a fixture

The hex is captured from the real encoders, not generated. If a typed encoder's output changes on purpose, print the new bytes and update that writer's `hex`, then check that every other implementation still decodes it:

```sh
SNOWED_DUMP_FIXTURES=1 swift test --filter dumpForFixtures                       # repo root
SNOWED_DUMP_FIXTURES=1 ./gradlew jvmTest --tests '*InteropFixtureTest*' -i        # implementations/kotlin
```
