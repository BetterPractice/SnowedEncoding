using System.Collections;
using System.Reflection;

namespace Snowed.Internal;

/// <summary>
/// Converts between CLR objects and <see cref="SnowedValue"/> trees using reflection.
/// This is the v1 implementation. A source-generation path is planned for a future version.
/// </summary>
internal sealed class ReflectionSerializer
{
    private readonly SnowedSerializerOptions _options;

    internal ReflectionSerializer(SnowedSerializerOptions options) { _options = options; }

    // ── Serialization ─────────────────────────────────────────────────────

    /// <param name="value">The CLR value to convert.</param>
    /// <param name="depth">
    /// Number of containers enclosing <paramref name="value"/>. Only Arrays and Objects count
    /// (§7.2), so the check lives in <see cref="SerializeComplex"/>. Checking here, while the
    /// tree is built, also stops a self-referential object graph before it overflows the stack.
    /// </param>
    internal SnowedValue Serialize(object? value, int depth = 0)
    {
        if (value is null) return SnowedNull.Instance;

        Type type = value.GetType();

        // Custom converter
        var converter = _options.FindConverter(type);
        if (converter is not null) return converter.WriteCore(value, _options);

        // Built-in types
        return value switch
        {
            SnowedValue sv     => sv,               // e.g. a SnowedDecimal property, written as-is
            bool b             => SnowedValue.Create(b),
            sbyte n            => SnowedValue.Create((long)n),
            short n            => SnowedValue.Create((long)n),
            int n              => SnowedValue.Create((long)n),
            long n             => SnowedValue.Create(n),
            byte n             => SnowedValue.Create((ulong)n),
            ushort n           => SnowedValue.Create((ulong)n),
            uint n             => SnowedValue.Create((ulong)n),
            ulong n            => SnowedValue.Create(n),
            float f            => SnowedValue.Create((double)f),
            double f           => SnowedValue.Create(f),
            decimal d          => SnowedValue.Create(d),
            DateTime dt        => SnowedValue.Create(new DateTimeOffset(dt, TimeSpan.Zero)),
            DateTimeOffset dto => SnowedValue.Create(dto),
            string s           => SnowedValue.Create(s),
            byte[] bytes       => SnowedValue.Create(bytes),
            Memory<byte> m     => SnowedValue.Create(m),
            ReadOnlyMemory<byte> m => SnowedValue.Create(m),
            Guid g             => SnowedValue.Create(g),
            Enum e             => SerializeEnum(e),
            _                  => SerializeComplex(value, type, depth)
        };
    }

    private SnowedValue SerializeComplex(object value, Type type, int depth)
    {
        // Nullable<T> is unwrapped before this point (null check at top handles null)

        // Every path below produces an Array or Object; the root container is depth 1.
        if (depth >= _options.MaxDepth)
            throw new SnowedException($"Maximum nesting depth {_options.MaxDepth} exceeded");

        // Maps (any key type, string keys included) are Key-Value Arrays (§5.11.1). Keys are
        // values, so they keep their own type and exact spelling. The pair Objects are a second
        // level, so keys and values sit two levels below the Key-Value Array.
        if (TryGetMapEntries(value, type, out var entries))
        {
            var kva = SnowedValue.CreateKeyValueArray();
            foreach (var (k, v) in entries)
                kva.Add(Serialize(k, depth + 2), Serialize(v, depth + 2));
            return kva;
        }

        // IEnumerable (non-string, non-dictionary)
        if (value is IEnumerable enumerable && value is not string)
        {
            var arr = new SnowedArray();
            foreach (var item in enumerable)
                arr.Add(Serialize(item, depth + 1));
            return arr;
        }

        // POCO — serialize public instance properties
        return SerializePoco(value, type, depth);
    }

    // An enum is written as a String holding its name (Flags combinations as "A, B"), as the
    // Kotlin and Swift implementations write theirs.
    private static SnowedString SerializeEnum(Enum e) => SnowedValue.Create(e.ToString());

    private SnowedValue SerializePoco(object value, Type type, int depth)
    {
        var obj = SnowedValue.CreateObject();
        foreach (var prop in GetProperties(type))
        {
            if (prop.GetCustomAttribute<SnowedIgnoreAttribute>() is not null) continue;
            string key = GetKeyName(prop);
            object? propValue = prop.GetValue(value);
            obj[key] = Serialize(propValue, depth + 1);
        }
        return obj;
    }

    // ── Deserialization ───────────────────────────────────────────────────

    internal object? Deserialize(SnowedValue value, Type targetType, int depth = 0)
    {
        if (depth > _options.MaxDepth)
            throw new SnowedException($"Maximum deserialization depth {_options.MaxDepth} exceeded");

        // Custom converter
        var converter = _options.FindConverter(targetType);
        if (converter is not null) return converter.ReadCore(value, _options);

        // Null
        if (value is SnowedNull)
        {
            if (targetType.IsValueType && Nullable.GetUnderlyingType(targetType) is null)
                throw new SnowedTypeMismatchException(typeof(SnowedNull), targetType, "target is a non-nullable value type");
            return null;
        }

        // Unwrap Nullable<T>
        Type underlying = Nullable.GetUnderlyingType(targetType) ?? targetType;

        // SnowedValue passthrough
        if (underlying == typeof(SnowedValue) || underlying.IsAssignableTo(typeof(SnowedValue)))
            return underlying.IsInstanceOfType(value) ? value : throw Mismatch(value, underlying);

        return underlying switch
        {
            _ when underlying == typeof(bool)              => CoerceToBool(value),
            _ when underlying == typeof(sbyte)             => (sbyte)CoerceToInt64(value, underlying),
            _ when underlying == typeof(short)             => (short)CoerceToInt64(value, underlying),
            _ when underlying == typeof(int)               => (int)CoerceToInt64(value, underlying),
            _ when underlying == typeof(long)              => CoerceToInt64(value, underlying),
            _ when underlying == typeof(byte)              => (byte)CoerceToUInt64(value, underlying),
            _ when underlying == typeof(ushort)            => (ushort)CoerceToUInt64(value, underlying),
            _ when underlying == typeof(uint)              => (uint)CoerceToUInt64(value, underlying),
            _ when underlying == typeof(ulong)             => CoerceToUInt64(value, underlying),
            _ when underlying == typeof(float)             => (float)CoerceToFloat64(value),
            _ when underlying == typeof(double)            => CoerceToFloat64(value),
            _ when underlying == typeof(decimal)           => CoerceToDecimal(value),
            _ when underlying == typeof(DateTime)          => CoerceToDateTime(value).UtcDateTime,
            _ when underlying == typeof(DateTimeOffset)    => CoerceToDateTime(value),
            _ when underlying == typeof(string)            => CoerceToString(value),
            _ when underlying == typeof(byte[])            => CoerceToBinary(value),
            _ when underlying == typeof(Guid)              => CoerceToGuid(value),
            _ when underlying.IsEnum                       => CoerceToEnum(value, underlying),
            _ => DeserializeComplex(value, underlying, depth)
        };
    }

    private object DeserializeComplex(SnowedValue value, Type type, int depth)
    {
        // Array types
        if (type.IsArray)
        {
            var arr = RequireArray(value);
            Type elem = type.GetElementType()!;
            Array result = Array.CreateInstance(elem, arr.Count);
            for (int i = 0; i < arr.Count; i++)
                result.SetValue(Deserialize(arr[i], elem, depth + 1), i);
            return result;
        }

        // List<T> or IList<T>
        if (type.IsGenericType)
        {
            Type genDef = type.GetGenericTypeDefinition();
            Type[] args = type.GetGenericArguments();

            if (genDef == typeof(List<>) || genDef == typeof(IList<>) || genDef == typeof(ICollection<>) ||
                genDef == typeof(IEnumerable<>))
            {
                var arr = RequireArray(value);
                Type listType = typeof(List<>).MakeGenericType(args[0]);
                var list = (IList)Activator.CreateInstance(listType)!;
                foreach (var item in arr.Items)
                    list.Add(Deserialize(item, args[0], depth + 1));
                return list;
            }

        }

        if (FindGenericMapInterface(type) is { } mapInterface)
            return DeserializeMap(value, type, mapInterface, depth);

        // POCO
        return DeserializePoco(value, type, depth);
    }

    /// <summary>
    /// A map from a Key-Value Array, keys decoded as the map's key type, or from an Object, each
    /// key read as a String value of the key type (§5.11.1). A key the map already holds by its
    /// own equality (e.g. Float64 <c>0.0</c> and <c>-0.0</c> as <see cref="double"/>) is an error.
    /// </summary>
    private object DeserializeMap(SnowedValue value, Type type, Type mapInterface, int depth)
    {
        Type[] args = mapInterface.GetGenericArguments();
        Type concrete = type.IsInterface || type.IsAbstract
            ? typeof(Dictionary<,>).MakeGenericType(args)
            : type;
        if (!typeof(IDictionary<,>).MakeGenericType(args).IsAssignableFrom(concrete))
            throw new SnowedException($"Cannot deserialize map type {type.FullName}: it doesn't implement IDictionary<{args[0].Name}, {args[1].Name}>");
        object map = Activator.CreateInstance(concrete)
            ?? throw new SnowedException($"Cannot create instance of {concrete.FullName}");
        var add = MapAdder(args[0], args[1]);

        switch (value)
        {
            case SnowedKeyValueArray kva:
                foreach (var pair in kva.Pairs)
                    add(map, Deserialize(pair.Key, args[0], depth + 2), Deserialize(pair.Value, args[1], depth + 2));
                break;
            case SnowedObject obj:
                foreach (var kv in obj.Pairs)
                    add(map, Deserialize(SnowedValue.Create(kv.Key), args[0], depth + 1), Deserialize(kv.Value, args[1], depth + 1));
                break;
            default:
                throw Mismatch(value, type);
        }
        return map;
    }

    private static readonly System.Collections.Concurrent.ConcurrentDictionary<(Type, Type), Action<object, object?, object?>> MapAdders = new();

    private static Action<object, object?, object?> MapAdder(Type keyType, Type valueType)
        => MapAdders.GetOrAdd((keyType, valueType), static t =>
            typeof(ReflectionSerializer).GetMethod(nameof(AddMapEntry), BindingFlags.NonPublic | BindingFlags.Static)!
                .MakeGenericMethod(t.Item1, t.Item2)
                .CreateDelegate<Action<object, object?, object?>>());

    private static void AddMapEntry<TKey, TValue>(object map, object? key, object? value)
    {
        if (key is null)
            throw new SnowedException($"Map key decoded as null, which a map of {typeof(TKey).Name} keys can't hold");
        var dict = (IDictionary<TKey, TValue>)map;
        if (dict.ContainsKey((TKey)key))
            throw new SnowedException($"Duplicate map key {key}: equal to an earlier key as {typeof(TKey).Name} (§5.11.1)");
        dict.Add((TKey)key, (TValue)value!);
    }

    /// <summary>
    /// The fields of a record: an Object, or a Key-Value Array whose keys are all Strings, each
    /// normalized to NFC (§5.11.1). Two keys that are equal after NFC are an error.
    /// </summary>
    private static (IEnumerable<KeyValuePair<string, SnowedValue>> Fields, int ValueDepth) RecordFields(SnowedValue value, Type type)
    {
        if (value is SnowedObject obj) return (obj.Pairs, 1);
        if (value is not SnowedKeyValueArray kva) throw Mismatch(value, type);

        var fields = new List<KeyValuePair<string, SnowedValue>>(kva.Count);
        var rawByNfc = new Dictionary<string, string>(StringComparer.Ordinal);
        foreach (var pair in kva.Pairs)
        {
            if (pair.Key is not SnowedString s)
                throw new SnowedException(
                    $"Cannot read a Key-Value Array with a {pair.Key.GetType().Name} key as {type.Name}: record field names must be Strings (§5.11.1)");
            string nfc = KeyNormalization.Normalize(s.Value);
            if (rawByNfc.TryGetValue(nfc, out var previous))
                throw KeyNormalization.Collision(previous, s.Value, nfc);
            rawByNfc[nfc] = s.Value;
            fields.Add(new(nfc, pair.Value));
        }
        return (fields, 2);
    }

    private object DeserializePoco(SnowedValue value, Type type, int depth)
    {
        var (fields, valueDepth) = RecordFields(value, type);
        object instance = Activator.CreateInstance(type)
            ?? throw new SnowedException($"Cannot create instance of {type.FullName}: no parameterless constructor");

        // Build a lookup of key → property. Keys from the wire are NFC (§6.1), so the property
        // names are normalized too, so that one declared with a non-NFC name still matches.
        // Matching is exact (ordinal): "Name" and "name" are different keys, as on every
        // other implementation.
        var propByKey = new Dictionary<string, PropertyInfo>(StringComparer.Ordinal);
        var nameByKey = new Dictionary<string, string>(StringComparer.Ordinal);
        foreach (var prop in GetProperties(type))
        {
            if (prop.GetCustomAttribute<SnowedIgnoreAttribute>() is not null) continue;
            string name = GetKeyName(prop);
            string key = KeyNormalization.Normalize(name);
            // Checked before the setter filter: a read-only property's key is still written on
            // encode, so it collides there too.
            if (nameByKey.TryGetValue(key, out var other) && other != name)
                throw new SnowedException(
                    $"Cannot map type {type.FullName}: {KeyNormalization.Collision(other, name, key).Message}");
            nameByKey[key] = name;
            if (prop.GetSetMethod() is null) continue;
            propByKey[key] = prop;
        }

        foreach (var kv in fields)
        {
            if (propByKey.TryGetValue(kv.Key, out var prop))
            {
                object? propVal = Deserialize(kv.Value, prop.PropertyType, depth + valueDepth);
                prop.SetValue(instance, propVal);
            }
            else if (_options.UnknownFieldHandling == UnknownFieldHandling.Error)
            {
                throw new SnowedException($"Unknown field '{kv.Key}' on type {type.Name}");
            }
        }

        return instance;
    }

    // ── Coercion helpers ──────────────────────────────────────────────────

    private static bool CoerceToBool(SnowedValue v)
    {
        if (v is SnowedBoolean b) return b.Value;
        throw Mismatch(v, typeof(bool));
    }

    private static long CoerceToInt64(SnowedValue v, Type target)
    {
        long result = v switch
        {
            SnowedInt64 i  => i.Value,
            SnowedUInt64 u => checked((long)u.Value),
            SnowedFloat64 f when !f.Value.IsNaN() && !f.Value.IsInfinity() &&
                                  f.Value == Math.Truncate(f.Value) => (long)f.Value,
            _ => throw Mismatch(v, target)
        };
        // Range check for smaller integer types
        return target switch
        {
            _ when target == typeof(sbyte) => result is >= sbyte.MinValue  and <= sbyte.MaxValue  ? result : throw Overflow(result, target),
            _ when target == typeof(short) => result is >= short.MinValue  and <= short.MaxValue  ? result : throw Overflow(result, target),
            _ when target == typeof(int)   => result is >= int.MinValue    and <= int.MaxValue    ? result : throw Overflow(result, target),
            _                              => result
        };
    }

    private static ulong CoerceToUInt64(SnowedValue v, Type target)
    {
        ulong result = v switch
        {
            SnowedUInt64 u => u.Value,
            SnowedInt64 i  => i.Value >= 0 ? (ulong)i.Value : throw Overflow(i.Value, target),
            SnowedFloat64 f when !f.Value.IsNaN() && !f.Value.IsInfinity() && f.Value >= 0 &&
                                  f.Value == Math.Truncate(f.Value) => (ulong)f.Value,
            _ => throw Mismatch(v, target)
        };
        return target switch
        {
            _ when target == typeof(byte)   => result <= byte.MaxValue   ? result : throw Overflow(result, target),
            _ when target == typeof(ushort) => result <= ushort.MaxValue ? result : throw Overflow(result, target),
            _ when target == typeof(uint)   => result <= uint.MaxValue   ? result : throw Overflow(result, target),
            _                               => result
        };
    }

    private static double CoerceToFloat64(SnowedValue v) => v switch
    {
        SnowedFloat64 f => f.Value,
        SnowedInt64 i   => (double)i.Value,
        SnowedUInt64 u  => (double)u.Value,
        _               => throw Mismatch(v, typeof(double))
    };

    private static decimal CoerceToDecimal(SnowedValue v) => v switch
    {
        SnowedDecimal d => d.ToDecimal(),           // exact or throws, never rounds (§5.9)
        SnowedInt64 i   => (decimal)i.Value,
        SnowedUInt64 u  => (decimal)u.Value,
        _               => throw Mismatch(v, typeof(decimal))
    };

    private static DateTimeOffset CoerceToDateTime(SnowedValue v)
    {
        if (v is SnowedDateTime dt) return dt.Value;
        throw Mismatch(v, typeof(DateTimeOffset));
    }

    private static string CoerceToString(SnowedValue v)
    {
        if (v is SnowedString s) return s.Value;
        throw Mismatch(v, typeof(string));
    }

    private static byte[] CoerceToBinary(SnowedValue v)
    {
        if (v is SnowedBinary b) return b.Value.ToArray();
        throw Mismatch(v, typeof(byte[]));
    }

    private static Guid CoerceToGuid(SnowedValue v)
    {
        if (v is SnowedUuid u) return u.Value;
        throw Mismatch(v, typeof(Guid));
    }

    private static object CoerceToEnum(SnowedValue v, Type enumType)
    {
        switch (v)
        {
            case SnowedString s:
                // By name only: Enum.TryParse also accepts digits, which a name never starts with.
                if (s.Value.Length > 0 && !char.IsAsciiDigit(s.Value[0]) && s.Value[0] is not ('-' or '+') &&
                    Enum.TryParse(enumType, s.Value, ignoreCase: false, out var named))
                    return named!;
                throw new SnowedException($"'{s.Value}' is not a name of enum {enumType.Name}");
            case SnowedInt64 i:  return Enum.ToObject(enumType, i.Value);
            case SnowedUInt64 u: return Enum.ToObject(enumType, u.Value);
            default:             throw Mismatch(v, enumType);
        }
    }

    private static SnowedArray RequireArray(SnowedValue v)
    {
        if (v is SnowedArray a) return a;
        throw Mismatch(v, typeof(IEnumerable<object>));
    }

    // ── Property helpers ──────────────────────────────────────────────────

    private static IEnumerable<PropertyInfo> GetProperties(Type type)
        => type.GetProperties(BindingFlags.Instance | BindingFlags.Public)
               .Where(p => p.CanRead);

    private string GetKeyName(PropertyInfo prop)
    {
        var attr = prop.GetCustomAttribute<SnowedPropertyNameAttribute>();
        if (attr is not null) return attr.Name;
        return _options.PropertyNamingPolicy?.ConvertName(prop.Name) ?? prop.Name;
    }

    // ── Map detection ─────────────────────────────────────────────────────

    /// <summary>
    /// Entries of a map: a type implementing <see cref="IDictionary{TKey, TValue}"/>,
    /// <see cref="IReadOnlyDictionary{TKey, TValue}"/> or the non-generic <see cref="IDictionary"/>,
    /// in the map's own enumeration order.
    /// </summary>
    private static bool TryGetMapEntries(object value, Type type, out IEnumerable<(object? Key, object? Value)> entries)
    {
        if (FindGenericMapInterface(type) is { } iface)
        {
            Type pairType = typeof(KeyValuePair<,>).MakeGenericType(iface.GetGenericArguments());
            PropertyInfo keyProp = pairType.GetProperty("Key")!;
            PropertyInfo valueProp = pairType.GetProperty("Value")!;
            entries = ((IEnumerable)value).Cast<object>().Select(p => (keyProp.GetValue(p), valueProp.GetValue(p)));
            return true;
        }
        if (value is IDictionary dict)
        {
            entries = dict.Cast<DictionaryEntry>().Select(e => ((object?)e.Key, e.Value));
            return true;
        }
        entries = [];
        return false;
    }

    /// <summary>The <c>IDictionary&lt;K, V&gt;</c> or <c>IReadOnlyDictionary&lt;K, V&gt;</c> that <paramref name="type"/> is or implements.</summary>
    private static Type? FindGenericMapInterface(Type type)
    {
        static bool IsMapInterface(Type t) =>
            t.IsGenericType && (t.GetGenericTypeDefinition() == typeof(IDictionary<,>) ||
                                t.GetGenericTypeDefinition() == typeof(IReadOnlyDictionary<,>));

        if (type.IsInterface && IsMapInterface(type)) return type;
        return type.GetInterfaces().FirstOrDefault(i => i.IsGenericType && i.GetGenericTypeDefinition() == typeof(IDictionary<,>))
            ?? type.GetInterfaces().FirstOrDefault(IsMapInterface);
    }

    // ── Error factories ───────────────────────────────────────────────────

    private static SnowedTypeMismatchException Mismatch(SnowedValue v, Type target)
        => new(v.GetType(), target);

    private static SnowedException Overflow(object raw, Type target)
        => new($"Value {raw} overflows target type {target.Name}");
}

// Small extension to avoid System.Double noise in calling code
file static class DoubleExtensions
{
    internal static bool IsNaN(this double d)       => double.IsNaN(d);
    internal static bool IsInfinity(this double d)  => double.IsInfinity(d);
}
