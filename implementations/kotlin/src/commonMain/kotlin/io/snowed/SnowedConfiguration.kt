package io.snowed

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// ── Enums ─────────────────────────────────────────────────────────────────────

/** How to handle object keys in encoded data that have no matching property on the target type. */
enum class UnknownKeyHandling {
    /** Silently skip unrecognised keys and their values (default). */
    Ignore,
    /** Throw [SnowedDecodeException] when an unrecognised key is encountered. */
    Error,
}

/**
 * How to handle duplicate keys within an encoded Object. Applies everywhere: typed classes,
 * maps and [SnowedValue].
 */
enum class DuplicateKeyHandling {
    /** The first occurrence wins; subsequent duplicates are skipped. */
    FirstWins,
    /** The last occurrence wins; earlier values are overwritten (default). */
    LastWins,
    /** Throw [SnowedDecodeException] when a duplicate key is encountered. */
    Error,
}

/**
 * The version of the Snowed spec an encoder writes for (§7.4). Decoding always accepts both.
 *
 * | Target | Binary, String, Decimal, UUID | Document Header |
 * |---|---|---|
 * | [V0_4] (default) | 0x90–0x93, varuint length | `FE 01` before the root value, unless [SnowedConfiguration.Builder.writeDocumentHeader] is `false` |
 * | [V0_3] | 0x10–0x13, fixed 8-byte length | never |
 *
 * Every other type is written identically for both. Use [V0_3] while some readers only
 * know 0.3, since they misread 0.4 output (§4.4).
 */
enum class EncodingTarget(
    /** The spec version, `"0.3"` or `"0.4"`. */
    val version: String,
) {
    /** Snowed 0.3: fixed-length Binary family (0x10–0x13), no Document Header. */
    V0_3("0.3"),
    /** Snowed 0.4 (default): varuint Binary family (0x90–0x93) and a Document Header (revision 1). */
    V0_4("0.4");

    override fun toString() = version

    companion object {
        /**
         * The target for a version string such as `"0.3"`.
         * @throws IllegalArgumentException for any other string; there's no fallback.
         */
        fun of(version: String): EncodingTarget = entries.firstOrNull { it.version == version }
            ?: throw IllegalArgumentException(
                "Unknown Snowed encoding target \"${version.take(20)}\" (supported: ${entries.joinToString { it.version }})"
            )
    }
}

/** How property serial names are mapped to Snowed object keys. */
enum class SnowedNamingStrategy {
    /** `PascalCase` → `camelCase`. */
    CamelCase,
    /** `camelCase` / `PascalCase` → `snake_case`. Acronyms are one word: `userID` → `user_id`. */
    SnakeCase,
}

/**
 * Sets the exact Snowed object key for a property, bypassing [SnowedConfiguration.namingStrategy].
 *
 * `@SerialName` changes the serial name, which the naming strategy then transforms (kotlinx gives
 * formats no way to tell a `@SerialName` from a property name). Use `@SnowedName` when a key must
 * be written verbatim, e.g. `@SnowedName("UserID") val userId: String`.
 */
@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.PROPERTY)
annotation class SnowedName(val name: String)

// ── Configuration ─────────────────────────────────────────────────────────────

/**
 * Immutable configuration for [SnowedFormat]. Build with the [SnowedFormat]
 * constructor lambda:
 *
 * ```kotlin
 * val snowed = SnowedFormat {
 *     namingStrategy = SnowedNamingStrategy.CamelCase
 *     unknownKeys    = UnknownKeyHandling.Ignore
 *     target         = EncodingTarget.V0_3   // for readers that only know Snowed 0.3
 * }
 * ```
 */
class SnowedConfiguration internal constructor(builder: Builder) {
    val namingStrategy: SnowedNamingStrategy? = builder.namingStrategy
    val unknownKeys: UnknownKeyHandling = builder.unknownKeys
    val duplicateKeys: DuplicateKeyHandling = builder.duplicateKeys
    val encodeDefaults: Boolean = builder.encodeDefaults
    val explicitNulls: Boolean = builder.explicitNulls
    val coerceInputValues: Boolean = builder.coerceInputValues
    val maxDepth: Int = builder.maxDepth
    val classDiscriminator: String = builder.classDiscriminator
    val serializersModule: SerializersModule = builder.serializersModule
    val target: EncodingTarget = builder.target
    val writeDocumentHeader: Boolean = builder.writeDocumentHeader

    init {
        require(maxDepth >= 1) { "maxDepth must be at least 1, was $maxDepth" }
        val discriminatorBytes = classDiscriminator.encodeToByteArray().size
        require(discriminatorBytes in 1..255) {
            "classDiscriminator must be 1 to 255 UTF-8 bytes, was $discriminatorBytes"
        }
    }

    class Builder {
        /** `null` = serial names used as-is. */
        var namingStrategy: SnowedNamingStrategy? = null
        var unknownKeys: UnknownKeyHandling = UnknownKeyHandling.Ignore
        var duplicateKeys: DuplicateKeyHandling = DuplicateKeyHandling.LastWins
        /**
         * When `true` (default), every property is written, including those equal to their
         * default value. Swift and C# peers require non-optional keys to be present, so leave
         * this `true` when other implementations read the output.
         */
        var encodeDefaults: Boolean = true
        /**
         * When `true` (default), a `null` property is written as Snowed Null. When `false`, the
         * key is omitted, as Swift's synthesized `Codable` does. Either form decodes everywhere.
         */
        var explicitNulls: Boolean = true
        /**
         * When `true`, a property with a default value keeps that default when the wire has
         * Null for a non-nullable property, or an unknown name for an enum property.
         */
        var coerceInputValues: Boolean = false
        /**
         * Maximum nesting depth of Arrays and Objects (spec §7.2), for both decoding and
         * encoding. The root container is depth 1; scalars don't count.
         */
        var maxDepth: Int = 64
        /** Object key used for the class discriminator in polymorphic encoding. */
        var classDiscriminator: String = "type"
        var serializersModule: SerializersModule = EmptySerializersModule()
        /**
         * The spec version to write for (§7.4): [EncodingTarget.V0_4] (default) or
         * [EncodingTarget.V0_3]. From a string, use `EncodingTarget.of("0.3")`, which rejects
         * unknown versions. Decoding reads both forms whatever this is.
         */
        var target: EncodingTarget = EncodingTarget.V0_4
        /**
         * When `true` (default), each encoded document starts with a Document Header (`FE 01`,
         * §7.3) naming the format revision. Set `false` to suppress it. Target 0.3 never writes one.
         */
        var writeDocumentHeader: Boolean = true
    }

    companion object {
        val Default = SnowedConfiguration(Builder())
    }
}

/** Converts a serial name according to the given [SnowedNamingStrategy], or returns it unchanged. */
internal fun String.applyNamingStrategy(strategy: SnowedNamingStrategy?): String = when (strategy) {
    null -> this
    SnowedNamingStrategy.CamelCase -> if (isEmpty() || !first().isUpperCase()) this
        else first().lowercaseChar() + substring(1)
    SnowedNamingStrategy.SnakeCase -> toSnakeCase()
}

/**
 * `camelCase` / `PascalCase` → `snake_case`, treating a run of capitals as one word:
 * `userID` → `user_id`, `HTTPServer` → `http_server`, `URL` → `url`.
 */
private fun String.toSnakeCase(): String {
    val sb = StringBuilder(length + 4)
    for (i in indices) {
        val c = this[i]
        if (c.isUpperCase()) {
            val prev = if (i > 0) this[i - 1] else null
            val next = if (i + 1 < length) this[i + 1] else null
            val startsWord = prev != null && prev != '_' &&
                (!prev.isUpperCase() || (next != null && next.isLowerCase()))
            if (startsWord) sb.append('_')
            sb.append(c.lowercaseChar())
        } else {
            sb.append(c)
        }
    }
    return sb.toString()
}

/**
 * Per-call cache of the wire keys for each class descriptor: `@SnowedName` if present,
 * otherwise the serial name transformed by the naming strategy, then normalized to NFC (§6.1)
 * so they match normalized keys from the wire.
 */
@OptIn(ExperimentalSerializationApi::class)
internal class KeyNames(private val strategy: SnowedNamingStrategy?) {
    private val cache = HashMap<SerialDescriptor, Array<String>>()

    fun of(descriptor: SerialDescriptor): Array<String> = cache.getOrPut(descriptor) {
        Array(descriptor.elementsCount) { i ->
            normalizeKey(
                descriptor.getElementAnnotations(i).filterIsInstance<SnowedName>().firstOrNull()?.name
                    ?: descriptor.getElementName(i).applyNamingStrategy(strategy)
            )
        }
    }
}
