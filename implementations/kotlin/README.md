# Snowed — Kotlin Implementation

Kotlin implementation of the [Snowed binary encoding format](../../spec/snowed-spec.md).

## Requirements

- Kotlin 2.4+
- JVM 21+ (primary target)
- `kotlinx.serialization` 1.13+ (compiler plugin + runtime)
- No runtime dependencies beyond the Kotlin standard library and `kotlinx.serialization`

---

## Architecture

This implementation is built on [`kotlinx.serialization`](https://github.com/Kotlin/kotlinx.serialization).
Rather than walking object graphs using reflection, `SnowedFormat` implements the
`BinaryFormat` interface — the `kotlinx.serialization` compiler plugin generates
`KSerializer` instances for `@Serializable` classes, and those serializers call into
`SnowedEncoder` / `SnowedDecoder` to produce and consume the wire bytes.

This means:

- No reflection at runtime — safe for use with R8 / ProGuard.
- Works with `@Serializable` data classes, sealed classes, objects, and value classes.
- Custom serializers integrate via `SerializersModule`, not a converter list.
- Polymorphic class hierarchies are supported natively via `@Polymorphic` /
  `@SerialName` without any additional configuration.
- Encoding streams: each value is written the moment the serializer produces it,
  and nothing is kept afterwards. Decoding parses one value into a `SnowedValue`
  tree that the serializers then read, so field order on the wire doesn't
  matter and every value, at any depth, goes through the same code path.

---

## Usage

### Basic encode and decode

```kotlin
import io.snowed.SnowedFormat

@Serializable
data class SensorReading(
    val deviceId: String,
    val temperature: Double,
    val recordedAt: SnowedDateTime,
)

val snowed = SnowedFormat()

// Encode
val bytes: ByteArray = snowed.encodeToByteArray(reading)

// Decode
val reading: SensorReading = snowed.decodeFromByteArray(bytes)
```

The `encodeToByteArray` / `decodeFromByteArray` extension functions use reified
type parameters and are the primary entry points. The lower-level
`BinaryFormat` overloads that accept an explicit `KSerializer` are also available:

```kotlin
snowed.encodeToByteArray(SensorReading.serializer(), reading)
snowed.decodeFromByteArray(SensorReading.serializer(), bytes)
```

### Wire format version (0.4 and 0.3)

By default the encoder writes Snowed 0.4: each document starts with a Document
Header, `FE 01` (spec §7.3), and Binary, String, Decimal and UUID use the
varuint-length types 0x90–0x93 (§5.7). Parsers that only know Snowed 0.3 can't
read that, so while any reader is still on 0.3, target it instead:

```kotlin
val legacy = SnowedFormat { target = EncodingTarget.V0_3 }        // 0x10–0x13, 8-byte lengths, no header
val bare   = SnowedFormat { writeDocumentHeader = false }         // 0.4 without the FE 01 header
val fromText = SnowedFormat { target = EncodingTarget.of("0.3") }   // throws for anything but "0.3" / "0.4"
```

| Option | Default | Effect |
|---|---|---|
| `target` | `EncodingTarget.V0_4` | `V0_4`: Binary family 0x90–0x93 with minimal varuint lengths. `V0_3`: 0x10–0x13 with a fixed 8-byte little-endian length, and never a header. Every other type is written the same way for both (§7.4). |
| `writeDocumentHeader` | `true` | Write `FE 01` before the root value. Only matters for `V0_4`. |

Decoding doesn't depend on these options. Every decoder accepts both
Binary-family forms (fixed-length 0x10–0x3F and varuint 0x90–0xAF), in any mix
within one document, and a document with or without a header. A header naming
any revision, including 0 or one newer than this library knows, is accepted
and doesn't change how the document is parsed. A header is valid only before
the root value: 0xFE anywhere else a value is expected, a second header, or a
header with no value after it is a `SnowedDecodeException`. To see which
revision a document names, call `SnowedFormat.documentRevision(bytes)`: `1` for
0.4, `null` when there's no header. It reads only the header.

Bytes that belong to no type are errors wherever a value is expected (§4.5):
the reserved ranges 0xB0–0xDF and 0xF0–0xFD, and the Vector element types
0xE0–0xEF. They're never rounded down. In an Object's key-length position, any
byte from 0x01 to 0xFF is still a key length. Vector (0x94) is a draft in the
spec and isn't implemented yet: like any unknown subtype in 0x94–0xAF, it
decodes as Binary.

### JVM streaming (JVM target only)

The `BinaryFormat` interface operates on `ByteArray`. On the JVM, extension
functions are provided for `InputStream` and `OutputStream`:

```kotlin
// Encode to stream, as the value is serialized
snowed.encodeTo(outputStream, reading)
outputStream.flush()

// Decode from stream: reads exactly one value, and its header if any (spec §7.1)
val reading: SensorReading = snowed.decodeFrom(inputStream)
```

Each `encodeTo` call writes one document, with its own Document Header unless
it's suppressed or targeting 0.3, so a stream of several values has a header
before each one. `decodeFrom` reads the optional header together with the value
that follows it.

`encodeTo` writes as it serializes, so the whole encoding is never held in
memory. Scalars, keys and length prefixes go through an 8 KB buffer; a
`ByteArray` of 8 KB or more is written straight from your array to the stream,
so it is copied once. It doesn't flush the stream; call `flush()` when the
message should go out.

Because bytes go out as they are produced, a failure part-way through (a
`SnowedEncodeException` such as a lone surrogate in a string, or an exception
from a custom serializer) leaves a partial value in the stream. Treat the
connection as broken. If you need all-or-nothing, encode first:
`stream.write(snowed.encodeToByteArray(value))`.

`decodeFrom` reads only the bytes of one value and leaves the stream positioned
just after it, so a stream holding several values can be read by calling it
repeatedly. It reads byte by byte where it has to, so pass a
`BufferedInputStream` and keep reading from that same stream. The whole value is
held in memory while it's decoded. A Binary payload up to 1 MB is read straight
into the array your property receives. A larger one is read in 1 MB chunks and
joined once, so a hostile length prefix can't make it allocate more than the
peer actually sends plus 1 MB.

An `IOException` from either stream propagates unchanged, so a dropped
connection is distinguishable from a malformed message
(`SnowedDecodeException`).

### Untyped documents

When no target type is known at compile time, decode into `SnowedValue`:

```kotlin
val value: SnowedValue = snowed.decodeFromByteArray(bytes)

when (value) {
    is SnowedValue.Object -> value.entries["name"]?.let { println(it) }
    is SnowedValue.Array  -> value.elements.forEach { println(it) }
    is SnowedValue.Str    -> println(value.value)
    else -> {}
}
```

Encode a `SnowedValue` directly:

```kotlin
val doc = SnowedValue.Object(mapOf(
    "x" to SnowedValue.Int64(1),
    "y" to SnowedValue.Int64(2),
))
val bytes = snowed.encodeToByteArray<SnowedValue>(doc)
```

`encodeToSnowedValue(value)` and `decodeFromSnowedValue<T>(tree)` convert
between typed values and `SnowedValue` without going through bytes.

---

## Type mapping

Which Kotlin type to use for each Snowed type, and what Swift uses, so models on
both platforms agree:

| Snowed type | Kotlin type | Swift type | Notes |
|---|---|---|---|
| Null (0x00) | `null` of any nullable type | `nil` | |
| Bool (0x02/0x03) | `Boolean` | `Bool` | |
| Int64 (0x04) | `Long`, `Int`, `Short`, `Byte` | `Int`, `Int8`–`Int64` | |
| UInt64 (0x05) | `ULong`, `UInt`, `UShort`, `UByte` | `UInt`, `UInt8`–`UInt64` | |
| Float64 (0x08) | `Double`, `Float` | `Double`, `Float` | |
| DateTime (0x09) | `kotlin.time.Instant`, `SnowedDateTime`, or `java.time.Instant` with `InstantSerializer` | `Date` | `Instant` keeps sub-millisecond precision to within ~0.1 µs for present-day dates |
| Binary (0x90 / 0x10) | `ByteArray` | `Data` | |
| String (0x91 / 0x11) | `String`, `Char` (one character), enums (by serial name) | `String`, `String`-backed enums | |
| Decimal (0x92 / 0x12) | `SnowedDecimal`, or `java.math.BigDecimal` with `BigDecimalSerializer` | `Decimal` | Scale isn't preserved |
| UUID (0x93 / 0x13) | `kotlin.uuid.Uuid`, `SnowedUuid`, or `java.util.UUID` with `JavaUuidSerializer` | `UUID` | |
| Array (0x40) | `List`, `Set`, arrays | `Array` | |
| Key-Value Array (0x41) | `Map<K, V>`, any key type | `Dictionary`, any key type | Maps |
| Object (0x80) | `@Serializable` classes | `Codable` structs and classes | Records |

The Binary family has two wire forms (§5.7.1): 0x90–0x93 with a varuint length,
written by default, and 0x10–0x13 with an 8-byte length, written for target
0.3. Both decode to the same Kotlin value.

A plain `String` property does **not** read a Decimal or UUID, and a `Long` does
not read a DateTime. Declare the property with the Snowed type, as shown in the
table.

**Decoding is lenient across numeric types, as in Swift.** Integer properties
accept Int64, UInt64 and integral Float64 values, with exact range checks. A
value that doesn't fit is a `SnowedDecodeException`, never silently truncated.
`Double` and `Float` accept Float64, Int64 and UInt64.

**Maps and records** (spec §5.11.1). A `Map<K, V>` is written as a Key-Value
Array (0x41): a list of `{k, v}` pairs whose keys keep their own type, so
`Map<Int, _>` key `1` is Int64 `1`, not `"1"`. Any key type works, including
`String`, enums, `SnowedUuid`, `Double` and `@Serializable` classes. A `String`
key is a value, so it isn't NFC-normalized and has no 255-byte limit.
`@Serializable` classes are records and are written as Objects (0x80).

Reading is lenient both ways:
- A map also reads an Object; each object key is read as a String key, so that
  works for `String` and enum keys. An empty Object is an empty map.
- A class also reads a Key-Value Array whose keys are all Strings, matching
  field names after NFC.

Two keys that are different on the wire but equal as Kotlin keys, such as Int64
`1` and UInt64 `1` into a `Map<Long, _>`, are a `SnowedDecodeException`, never a
silent overwrite.

**JVM types.** Add `SnowedJvmModule` to use `UUID`, `BigDecimal` and `Instant`
as `@Contextual` properties:

```kotlin
val snowed = SnowedFormat { serializersModule = SnowedJvmModule }

@Serializable
data class Song(@Contextual val id: UUID, @Contextual val addedAt: Instant)
```

Or annotate individual properties, e.g.
`@Serializable(with = JavaUuidSerializer::class) val id: UUID`.

---

## Configuration

`SnowedFormat` is created with an optional configuration lambda following the
`kotlinx.serialization` convention:

```kotlin
val snowed = SnowedFormat {
    namingStrategy     = SnowedNamingStrategy.CamelCase
    unknownKeys        = UnknownKeyHandling.Ignore
    duplicateKeys      = DuplicateKeyHandling.LastWins
    encodeDefaults     = true
    explicitNulls      = true
    coerceInputValues  = false
    maxDepth           = 64
    classDiscriminator = "type"
    target             = EncodingTarget.V0_4
    writeDocumentHeader = true
    serializersModule  = SerializersModule {
        contextual(MyCustomSerializer)
    }
}
```

### `namingStrategy`

**Type:** `SnowedNamingStrategy?`
**Default:** `null` (serial names used as-is)

Controls how serial names are mapped to Snowed object keys on both encode and
decode.

| Value | Behaviour |
|---|---|
| `null` | Serial name used unchanged |
| `SnowedNamingStrategy.CamelCase` | `PascalCase` → `camelCase` |
| `SnowedNamingStrategy.SnakeCase` | `camelCase` / `PascalCase` → `snake_case`; a run of capitals is one word (`userID` → `user_id`, `HTTPServer` → `http_server`) |

The strategy is applied to the **serial name**, which is the `@SerialName` value
when there is one. kotlinx.serialization gives formats no way to tell the two
apart. To write a key verbatim, use `@SnowedName`:

```kotlin
@Serializable
data class User(
    @SnowedName("UserID") val userId: String,   // always "UserID"
    val displayName: String,                    // "display_name" under SnakeCase
)
```

Map keys and enum values are never transformed.

### `unknownKeys`

**Type:** `UnknownKeyHandling`
**Default:** `UnknownKeyHandling.Ignore`

Behaviour when the decoder encounters an object key that has no matching
property in the target `@Serializable` class. The class discriminator of a
polymorphic value is never treated as unknown.

| Value | Behaviour |
|---|---|
| `Ignore` | The key and its value are skipped silently |
| `Error` | A `SnowedDecodeException` is thrown |

### `duplicateKeys`

**Type:** `DuplicateKeyHandling`
**Default:** `DuplicateKeyHandling.LastWins`

Behaviour when the decoder encounters the same key more than once within a
single object. Applies to every decode: typed classes, maps and `SnowedValue`.
Encoders never produce duplicate keys; a naming-strategy collision is a
`SnowedEncodeException`.

| Value | Behaviour |
|---|---|
| `FirstWins` | The first occurrence is used; subsequent duplicates are skipped |
| `LastWins` | Each occurrence overwrites the previous; the last value is used |
| `Error` | A `SnowedDecodeException` is thrown |

### `encodeDefaults`

**Type:** `Boolean`
**Default:** `true`

When `true`, every property is written. When `false`, properties equal to their
declared default are omitted.

Leave this `true` when Swift or C# read the output. Swift's synthesized
`Codable` requires every non-optional key to be present, even for a property
with a default (`var enabled: Bool = true`), and throws `keyNotFound` otherwise.

### `explicitNulls`

**Type:** `Boolean`
**Default:** `true`

When `true`, a `null` property is written as Snowed Null. When `false`, its key
is omitted, which is what Swift's synthesized `Codable` does with `nil`. Every
implementation decodes both forms.

When decoding, a missing key for a nullable property without a default
decodes as `null`, so Kotlin reads Swift's output whatever this setting is. A
nullable property with a non-null default, such as `val s: String? = "x"`,
keeps that default when its key is missing. Omitting its `null` on encode
therefore doesn't round-trip.

### `coerceInputValues`

**Type:** `Boolean`
**Default:** `false`

When `true`, a property that has a default value keeps that default instead of
failing when the wire holds Null for a non-nullable property, or an unknown
name for an enum property. A property without a default still fails.

This is useful for schema evolution, e.g. when a peer adds an enum constant.

### `maxDepth`

**Type:** `Int`
**Default:** `64`

Maximum nesting depth of Arrays and Objects (spec §7.2), enforced in both
directions. The root container is depth 1, and scalars don't count. Exceeding
it is a `SnowedDecodeException` when decoding, which guards against stack
overflows from malicious documents, and a `SnowedEncodeException` when
encoding, so you never write data that a default decoder (Kotlin or any other
implementation) can't read. Raise it on every side together. Must be at least 1.

### `classDiscriminator`

**Type:** `String`
**Default:** `"type"`

The object key that holds the serial name of the concrete class of a
polymorphic value. See [Polymorphism](#polymorphism).

### `target` and `writeDocumentHeader`

**Types:** `EncodingTarget`, `Boolean`
**Defaults:** `EncodingTarget.V0_4`, `true`

Which version of the wire format to write, and whether to start each document
with a Document Header. See
[Wire format version](#wire-format-version-04-and-03). Decoding ignores both.

### `serializersModule`

**Type:** `SerializersModule`
**Default:** `EmptySerializersModule()`

The extension point for custom type serializers and polymorphic class
hierarchies. Multiple modules can be combined with `plus`:

```kotlin
val snowed = SnowedFormat {
    serializersModule = SnowedJvmModule + myModule
}
```

---

## Special Snowed Types

Snowed defines types that have no direct Kotlin common-code equivalent. They are
represented by wrapper types with bundled serializers, so they work in
`@Serializable` classes, lists, maps (as values) and nullable properties.

### DateTime

```kotlin
@Serializable(with = SnowedDateTimeSerializer::class)
@JvmInline
value class SnowedDateTime(val millisSinceEpoch: Double)
```

Encodes as wire type `0x09`: milliseconds since the Unix epoch (UTC) as a
`Double`. Negative values are before the epoch, and the fraction carries
sub-millisecond precision.

**`java.time.Instant`:** `Instant.toSnowedDateTime()` keeps the sub-millisecond
part as the fraction. `SnowedDateTime.toInstant()` rounds down to the
millisecond and keeps the fraction as nanoseconds, so `-1.5` ms is 1.5 ms before
the epoch. Float64 has 15–16 significant digits, so for present-day dates the
fraction is accurate to about a microsecond.

### Decimal

```kotlin
@Serializable(with = SnowedDecimalSerializer::class)
@JvmInline
value class SnowedDecimal(val value: String)
```

Encodes as wire type `0x92` (`0x12` for target 0.3). `value` is always in canonical form (§5.9): the
constructor rejects anything else, e.g. `SnowedDecimal("1.50")`. Use
`SnowedDecimal.parse("1.50")` to canonicalize plain decimal text (→ `"1.5"`).

When decoding, a payload that isn't plain decimal syntax (`abc`, `1e5`, `.5`)
is a `SnowedDecodeException`. A valid but non-canonical payload such as
`"001.50"` is accepted and canonicalized.

**`java.math.BigDecimal`:** `BigDecimal.toSnowedDecimal()` /
`SnowedDecimal.toBigDecimal()`. Scale is not preserved: `1.00` becomes `1`.

### UUID

```kotlin
@Serializable(with = SnowedUuidSerializer::class)
class SnowedUuid(val mostSignificantBits: Long, val leastSignificantBits: Long) {
    constructor(bytes: ByteArray)  // 16 bytes, RFC 4122 order
    val bytes: ByteArray           // a copy
}
```

Encodes as wire type `0x93` (`0x13` for target 0.3): 16 bytes in RFC 4122 byte order. `SnowedUuid` is
immutable, with value equality. `toString()` gives the lowercase hyphenated
form, and `SnowedUuid.parse(text)` accepts hyphenated or 32-digit text.

**`java.util.UUID`:** `UUID.toSnowedUuid()` / `SnowedUuid.toUuid()`. The JVM's
`mostSignificantBits` / `leastSignificantBits` are already the RFC 4122 halves,
so no byte swapping is needed. See
[platform-limitations.md](../../spec/platform-limitations.md).

---

## SnowedValue

`SnowedValue` is a sealed class covering every Snowed type except the draft
Vector, which decodes as `Binary` for now. It is the untyped document model, analogous to `JsonElement` in `kotlinx.serialization`.

```kotlin
sealed class SnowedValue {
    object Null                                              : SnowedValue()
    data class Bool(val value: Boolean)                      : SnowedValue()
    data class Int64(val value: Long)                        : SnowedValue()
    data class UInt64(val value: ULong)                      : SnowedValue()
    data class Float64(val value: Double)                    : SnowedValue()
    data class DateTime(val millisSinceEpoch: Double)        : SnowedValue()
    class Binary(bytes: ByteArray)                           : SnowedValue()  // immutable; .bytes is a copy, .size
    data class Str(val value: String)                        : SnowedValue()
    data class Decimal(val value: String)                    : SnowedValue()  // canonical only
    data class Uuid(val uuid: SnowedUuid)                    : SnowedValue()  // also Uuid(bytes)
    data class Array(val elements: List<SnowedValue>)        : SnowedValue()
    data class KeyValueArray(val pairs: List<Pair<SnowedValue, SnowedValue>>) : SnowedValue()  // maps, 0x41
    data class Object(val entries: Map<String, SnowedValue>) : SnowedValue()  // records, 0x80
}
```

`SnowedValue` is itself `@Serializable`, so it can appear as a property type in
any `@Serializable` data class where the field type is not known at compile time.

Object keys must be 1–255 UTF-8 bytes. An empty key can't be represented (its
length byte is the object terminator, §6), so encoding one is a
`SnowedEncodeException`.

Keys are written in Unicode NFC and normalized to NFC when read (spec §6.1), so
`"café"` typed with a combining accent and with a precomposed `é` is the same
key on every platform. Two keys in one object that are equal only after
normalization are an error in both directions, never merged; the 255-byte limit
applies to the NFC form. String values are never normalized.

---

## Polymorphism

Sealed class hierarchies work out of the box. The serial name of the concrete
class is written as an extra key, `"type"` by default (see `classDiscriminator`),
alongside the class's own properties:

```kotlin
@Serializable
sealed class Event

@Serializable
@SerialName("login")
data class LoginEvent(val userId: String) : Event()

@Serializable
@SerialName("logout")
data class LogoutEvent(val userId: String, val durationMs: Long) : Event()

// Encoded LoginEvent: { "type": "login", "userId": "abc123" }
val event: Event = snowed.decodeFromByteArray(bytes)
```

The key order of the discriminator doesn't matter when decoding. A concrete
class must serialize as an object, and must not have a property with the same
key as the discriminator; otherwise encoding throws `SnowedEncodeException`.

Open polymorphism (non-sealed class hierarchies) requires registration in
`serializersModule`:

```kotlin
val snowed = SnowedFormat {
    serializersModule = SerializersModule {
        polymorphic(Event::class) {
            subclass(LoginEvent::class)
            subclass(LogoutEvent::class)
        }
    }
}
```

Swift has no built-in polymorphic `Codable`. To read these objects in Swift,
decode the `"type"` key first and switch on it.

---

## Exceptions

| Exception | Thrown when |
|---|---|
| `SnowedEncodeException` | Encoding fails, e.g. an empty key or one over 255 bytes, a lone surrogate in a string, a custom serializer that writes no value |
| `SnowedDecodeException` | Decoding fails, e.g. invalid UTF-8, unexpected EOF, trailing bytes, a reserved type byte, a misplaced Document Header, a type mismatch or out-of-range number, an invalid decimal, an unknown key with `Error` handling, depth exceeded |

Both extend `SnowedException`, which extends kotlinx's `SerializationException`.
`catch (e: SerializationException)` therefore catches every failure, including
kotlinx's own `MissingFieldException` and unknown polymorphic subclasses. When
decoding, an `IllegalArgumentException` thrown by a class's `init` block
(`require(...)`) is wrapped in a `SnowedDecodeException`. Error messages include
the path of the failing value, e.g. `$.items[3].name`.

---

## Platform limitations

See [../../spec/platform-limitations.md](../../spec/platform-limitations.md)
for the full list. Key points for Kotlin:

- `BigDecimal`, `java.util.UUID` and `java.time.Instant` are JVM-only. Common
  code uses `SnowedDecimal`, `SnowedUuid` and `SnowedDateTime`.
- On Android, prefer `kotlin.time.Instant` and `kotlin.uuid.Uuid`: they work at every API level. `java.time.Instant` needs API 26 or core library desugaring.
- kotlinx's own serializers write `Instant` and `Uuid` as Strings; Snowed recognizes those serializers and writes DateTime and UUID instead, so they match Swift's `Date` and `UUID`. A custom `@Serializable(with = …)` serializer for either type is used as written. Convert with `toSnowedDateTime()` / `toKotlinInstant()` and `toSnowedUuid()` / `toKotlinUuid()`.
- `LocalDateTime` must not be used for DateTime fields; use `Instant` or
  `SnowedDateTime` directly.
- `Duration` has no Snowed equivalent; encode as Int64 milliseconds by
  convention.
- Key order: Kotlin writes keys in declaration order, Swift and Go sort them.
  Both are valid (§5.12), but the same value doesn't give the same bytes on
  every platform.

---

## Running tests

```sh
cd implementations/kotlin
./gradlew jvmTest
```

The JVM tests include the shared conformance vectors (`tests/conformance/`) and
the typed Swift/Kotlin fixtures (`tests/interop/`).
