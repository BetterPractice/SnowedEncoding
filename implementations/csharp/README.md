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

## Object keys

Keys are compared in Unicode Normalization Form C (spec §6.1). Keys are converted to NFC with `string.Normalize(NormalizationForm.FormC)` when encoding and decoding, and pure-ASCII keys skip the normalizer. Property names are normalized too, so a key from the wire matches a property whether either was written precomposed (`é`) or decomposed (`e` + U+0301). The 255-byte key limit applies to the NFC form, so a key that grows past 255 bytes under NFC is a decode error. Property names are matched exactly (ordinal, after NFC): `Name` and `name` are different keys.

`SnowedObject` stores keys in NFC, and its indexer, `TryGetValue` and `ContainsKey` normalize the key they are given, so `obj["é"]` finds the entry either way it is spelled.

Two keys in one object that are different strings but have the same NFC form throw `SnowedException`: when storing them in a `SnowedObject`, when encoding (a dictionary, or colliding property names), and when decoding, whatever the `DuplicateKeyHandling` setting. A type with two properties whose keys collide after NFC can't be encoded or decoded. Byte-identical duplicate keys on the wire follow `DuplicateKeyHandling` (default `LastWins`).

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
