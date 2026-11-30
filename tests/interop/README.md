# Typed interop fixtures

The conformance vectors (`tests/conformance/`) check the wire format through each implementation's dynamic value type. They can't catch bugs in the typed layers (Swift `Codable`, kotlinx.serialization, serde, and so on), where implementations choose which wire type a native type maps to.

These fixtures pin the bytes that each **typed** encoder writes for the same record, and every participating implementation decodes the other implementations' bytes into its own native model.

`song.json` describes the record in `song` (and `rating` per fixture). It covers UInt32 → UInt64 (0x05), `Data`/`ByteArray` → Binary (0x10), `Date` → DateTime (0x09), `Decimal` → Decimal (0x12), `UUID` → UUID (0x13), an enum as a String, a Boolean with a default, an Int-keyed and a String-keyed map → Key-Value Array (0x41), and three forms of an optional:

| Fixture | Writer | `rating` |
|---|---|---|
| `swift_rating_nil` | Swift | key omitted (Swift's `encodeIfPresent`) |
| `kotlin_rating_4` | Kotlin | Int64 4 |
| `kotlin_rating_null` | Kotlin | explicit Null |

Key order differs between writers: Swift sorts record keys and map entries (by encoded key), Kotlin uses declaration and insertion order. That's allowed by §5.11.1 and §5.12.

## Tests

| Implementation | Test | Checks |
|---|---|---|
| Swift | `implementations/swift/Tests/SnowedTests/InteropFixtureTests.swift` | its encoder still writes `swift_*`; decodes every fixture |
| Kotlin | `implementations/kotlin/src/jvmTest/kotlin/io/snowed/InteropFixtureTest.kt` | its encoder still writes `kotlin_*`; decodes every fixture |

## Changing a fixture

The hex is captured from the real encoders, not generated. If a typed encoder's output changes on purpose, print the new bytes and update that writer's `hex`, then check that every other implementation still decodes it:

```sh
SNOWED_DUMP_FIXTURES=1 swift test --filter dumpForFixtures                       # repo root
SNOWED_DUMP_FIXTURES=1 ./gradlew jvmTest --tests '*InteropFixtureTest*' -i        # implementations/kotlin
```
