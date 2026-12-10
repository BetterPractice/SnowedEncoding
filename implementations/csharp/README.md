# Snowed for .NET

C# implementation of the [Snowed binary encoding](https://github.com/BetterPractice/SnowedEncoding): a self-describing, streaming-friendly wire format with native `Binary`, `UUID`, `DateTime`, and `Decimal` types. The wire format is defined by the [specification](https://github.com/BetterPractice/SnowedEncoding/blob/main/spec/snowed-spec.md); this package is one of several conforming implementations.

| Package | Contents |
|---------|----------|
| `BetterPractice.Snowed` | Serializer, document object model, `HttpClient` extensions |
| `BetterPractice.Snowed.AspNetCore` | ASP.NET Core MVC input and output formatters |

```
dotnet add package BetterPractice.Snowed
dotnet add package BetterPractice.Snowed.AspNetCore   # servers only
```

Targets `net8.0` and `net10.0`. No dependencies beyond the framework.

## Serializing objects

```csharp
using Snowed;

public sealed class Patient
{
    [SnowedPropertyName("patient_id")]
    public required Guid PatientId { get; init; }

    [SnowedPropertyName("created_at")]
    public required DateTimeOffset CreatedAt { get; init; }

    [SnowedPropertyName("data")]
    public required byte[] Data { get; init; }      // encoded as native Binary, no base64

    [SnowedIgnore]
    public string? Transient { get; set; }
}

byte[] bytes = SnowedSerializer.Serialize(patient);
Patient? back = SnowedSerializer.Deserialize<Patient>(bytes);
```

Stream overloads exist for both directions, including `SerializeAsync` and `DeserializeAsync`, so large payloads never need to be buffered in full.

`SnowedSerializerOptions` controls naming policy, converters, how unknown fields and duplicate keys are handled, and `MaxDepth` (default 64), the maximum nesting of Arrays and Objects. `MaxDepth` applies to encoding as well as decoding, so `Serialize` and `Encode` throw `SnowedException` rather than write a document that `Deserialize` with the same options would reject. Custom types implement `SnowedConverter<T>`.

## Format version and Document Header

By default the serializer writes format 0.4: every document starts with a Document Header, `FE 01` (spec §7.3), and Binary, String, Decimal and UUID values are written as 0x90–0x93 with a varuint length. Two options in `SnowedSerializerOptions` change this:

| Option | Default | Effect |
|--------|---------|--------|
| `EncodingTarget` | `SnowedEncodingTarget.Version0_4` | `Version0_3` writes Binary, String, Decimal and UUID as 0x10–0x13 with a fixed 8-byte little-endian length and never writes a header, for readers that only know 0.3. Setting a value that isn't a defined `SnowedEncodingTarget` throws `ArgumentOutOfRangeException`. |
| `SuppressDocumentHeader` | `false` | `true` omits the header from 0.4 output. |

```csharp
// For services that haven't been upgraded yet: parsers for 0.3 misread 0.4 data.
var legacy = new SnowedSerializerOptions { EncodingTarget = SnowedEncodingTarget.Version0_3 };
byte[] bytes = SnowedSerializer.Serialize(patient, legacy);

// 0.4 without the 2-byte header, e.g. for many small values in a column you already version.
var bare = new SnowedSerializerOptions { SuppressDocumentHeader = true };

ulong? revision = SnowedSerializer.ReadDocumentRevision(bytes);   // 1 for 0.4, null if no header
```

These options affect encoding only. Decoding always accepts both Binary-family forms (0x10–0x13 fixed-length and 0x90–0x93 varuint, in any mix within one document) and a document with or without a header. A header is read only before the root value, and any revision is accepted, since it never changes how a document is parsed. Every top-level value the serializer writes gets its own header, including each of several values written one after another to a stream. Converters return `SnowedValue` trees, not bytes, so a nested value never carries a header of its own.

The decoder rejects bytes that are never values: the reserved ranges 0xB0–0xDF and 0xF0–0xFD, the Vector element types 0xE0–0xEF, and 0xFE anywhere but before the root. These fail wherever a value is expected, including inside a field the target type doesn't have, because their layout is unknown and they can't be skipped. Other unknown type bytes round down to their base type (spec §4.4), so 0x14 and 0x95 decode as Binary. Vector (0x94) is still a draft in the spec and isn't implemented yet; it decodes as Binary. In Object key-length position, bytes 0x90–0xFF are ordinary key lengths.

## Maps and records

A class or struct is a **record** and is written as an Object (0x80), one key per property. A dictionary is a **map** and is written as a Key-Value Array (0x41, spec §5.11.1), whatever its key type, including `string`. Any type implementing `IDictionary<TKey, TValue>`, `IReadOnlyDictionary<TKey, TValue>` or `IDictionary` is a map. Pairs are written in the dictionary's enumeration order.

Map keys are values, not field names. They keep their own type, so a `Dictionary<int, string>` key `1` is written as Int64 `1`, not the string `"1"`; keys can be any type the serializer handles (`Guid`, enums, records, ...). A `string` key is written exactly: it isn't NFC-normalized and has no 255-byte limit. Enums are written as a String holding their name and read from a name or an integer.

Decoding is lenient between the two forms:

- A dictionary reads a Key-Value Array, or an Object with each key read as a `string` value of the key type (so `Dictionary<string, T>` and enum-keyed dictionaries read Objects). An empty Object is an empty dictionary of any key type.
- A record reads an Object, or a Key-Value Array whose keys are all Strings. Each key is normalized to NFC and matched to a property; two keys equal after NFC, or a key that isn't a String, throw `SnowedException`.
- Two pairs with equal keys throw `SnowedException`, compared by Snowed type and value (Float64 by bit pattern) and then by the target dictionary's own equality: Float64 `0.0` and `-0.0` are different keys on the wire but the same `double` key, as are Int64 `1` and UInt64 `1` read as `long`. A Null key can't be stored in a `Dictionary` and throws too. Interface targets (`IDictionary<,>`, `IReadOnlyDictionary<,>`) are created as `Dictionary<,>`; a concrete target needs a parameterless constructor.

## Document model

When the shape is not known ahead of time, work with the value tree directly:

```csharp
SnowedValue value = SnowedSerializer.DeserializeValue(bytes);
if (value is SnowedObject obj && obj["patient_id"] is SnowedUuid id)
{
    // ...
}

byte[] encoded = SnowedSerializer.Encode(obj);
```

`SnowedKeyValueArray` holds a Key-Value Array as an ordered list of `KeyValuePair<SnowedValue, SnowedValue>`, so re-encoding writes the pairs in the same order. `Add` doesn't check for duplicates; encoding one with two equal keys throws `SnowedException`. `TryGetValue` looks a key up by Snowed type and value. An unassigned Array subtype (such as 0x42) still decodes as `SnowedArray`.

## Object keys

Object keys (record field names, not map keys) are compared in Unicode Normalization Form C (spec §6.1). Keys are converted to NFC with `string.Normalize(NormalizationForm.FormC)` when encoding and decoding, and pure-ASCII keys skip the normalizer. Property names are normalized too, so a key from the wire matches a property whether either was written precomposed (`é`) or decomposed (`e` + U+0301). The 255-byte key limit applies to the NFC form, so a key that grows past 255 bytes under NFC is a decode error. Property names are matched exactly (ordinal, after NFC): `Name` and `name` are different keys.

`SnowedObject` stores keys in NFC, and its indexer, `TryGetValue` and `ContainsKey` normalize the key they are given, so `obj["é"]` finds the entry either way it is spelled.

Two keys in one object that are different strings but have the same NFC form throw `SnowedException`: when storing them in a `SnowedObject`, when encoding colliding property names, and when decoding, whatever the `DuplicateKeyHandling` setting. A type with two properties whose keys collide after NFC can't be encoded or decoded. Byte-identical duplicate keys on the wire follow `DuplicateKeyHandling` (default `LastWins`).

## Decimals

`decimal` properties map to the Decimal type, written in canonical form (`1.50m` is written as `"1.5"`). Other platforms can send values that `decimal` can't hold: more than 28–29 significant digits, or a magnitude above ±7.9×10²⁸. Deserializing such a value into `decimal` throws `SnowedException`. It is never rounded.

`SnowedDecimal` keeps the canonical string, so it can hold any valid value. Use it as a property type, or read it from the document model:

```csharp
var d = (SnowedDecimal)SnowedSerializer.DeserializeValue(bytes);
string text = d.Value;                       // "123456789012345678901234567890"
if (d.TryGetDecimal(out decimal m)) { }      // false: it doesn't fit exactly
decimal n = d.ToDecimal();                   // throws SnowedException

SnowedDecimal parsed = SnowedDecimal.Parse("001.50");   // "1.5"
```

`SnowedDecimal.Parse` accepts plain notation only: an optional `-`, digits, and optionally `.` and digits. It throws `FormatException` for anything else, including `"NaN"`, `"Infinity"` and exponent notation. A Decimal is always finite.

## HttpClient

The `Snowed.Http` namespace adds Snowed equivalents of the JSON `HttpClient` helpers. Requests are sent with content type `application/snowed`.

```csharp
using Snowed.Http;

var created = await client.PostAsSnowedAsync<CreateRequest, CreateResponse>("/patients", request);
var patient = await client.GetFromSnowedAsync<Patient>($"/patients/{id}");
```

`PutAsSnowedAsync`, `PatchAsSnowedAsync`, and `ReadFromSnowedAsync` on `HttpContent` are also provided.

## ASP.NET Core

```csharp
builder.Services.AddControllers().AddSnowed();
```

Registers input and output formatters for `application/snowed`. Controllers then bind `[FromBody]` parameters and return results in Snowed with no further changes. Pass a `SnowedSerializerOptions` to `AddSnowed` to customize serialization server-wide.

## Versioning

Versions below 1.0 signal that the library API may still change. The wire format is governed by the specification, and every implementation in the repository is validated against the shared conformance vectors.

## License

MIT. See [LICENSE](https://github.com/BetterPractice/SnowedEncoding/blob/main/LICENSE).
