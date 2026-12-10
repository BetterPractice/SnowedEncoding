package io.snowed

import kotlinx.serialization.BinaryFormat
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.SerializationException
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.serializer

/**
 * The Snowed binary format entry point.
 *
 * Create an instance with optional configuration:
 *
 * ```kotlin
 * val snowed = SnowedFormat()  // defaults
 *
 * val snowed = SnowedFormat {
 *     namingStrategy = SnowedNamingStrategy.CamelCase
 *     unknownKeys    = UnknownKeyHandling.Ignore
 * }
 * ```
 *
 * Then encode and decode `@Serializable` types:
 *
 * ```kotlin
 * val bytes: ByteArray = snowed.encodeToByteArray(value)
 * val value: MyType    = snowed.decodeFromByteArray(bytes)
 * ```
 *
 * Output targets Snowed 0.4 and starts with a Document Header (`FE 01`) by default; see
 * [SnowedConfiguration.Builder.target] and [SnowedConfiguration.Builder.writeDocumentHeader].
 * Decoding accepts 0.3 and 0.4 data, with or without a header.
 *
 * Every failure is a [kotlinx.serialization.SerializationException]; Snowed's own are
 * [SnowedEncodeException] / [SnowedDecodeException]. Instances are immutable and thread-safe.
 */
class SnowedFormat(
    val configuration: SnowedConfiguration = SnowedConfiguration.Default,
) : BinaryFormat {

    constructor(block: SnowedConfiguration.Builder.() -> Unit)
        : this(SnowedConfiguration(SnowedConfiguration.Builder().also(block)))

    override val serializersModule get() = configuration.serializersModule

    // ── BinaryFormat ──────────────────────────────────────────────────────────

    override fun <T> encodeToByteArray(serializer: SerializationStrategy<T>, value: T): ByteArray {
        val writer = newWriter(ByteArrayBuilder())
        encodeTo(writer, serializer, value)
        return writer.toByteArray()
    }

    /** Decodes exactly one value; trailing bytes are an error (spec §7). */
    override fun <T> decodeFromByteArray(deserializer: DeserializationStrategy<T>, bytes: ByteArray): T =
        decodeOwnedTree(deserializer, newReader(ArraySource(bytes)).readRoot())

    // ── SnowedValue tree ──────────────────────────────────────────────────────

    /** Encodes [value] to a [SnowedValue] tree instead of bytes. */
    fun <T> encodeToSnowedValue(serializer: SerializationStrategy<T>, value: T): SnowedValue =
        SnowedReader(encodeToByteArray(serializer, value), maxDepth = Int.MAX_VALUE).readRoot()

    /** Decodes a typed value from a [SnowedValue] tree. The tree is not modified or shared. */
    fun <T> decodeFromSnowedValue(deserializer: DeserializationStrategy<T>, value: SnowedValue): T =
        decode(deserializer, value, ownsTree = false)

    // ── Internal ──────────────────────────────────────────────────────────────

    /**
     * Streams one document, [value], to a new [writer]: the Document Header (unless suppressed or
     * targeting 0.3), then the root value. This is the only place a header is written; nested
     * values, including those written by custom serializers through the same encoder, never
     * write one. On failure, the bytes before the failure have been written.
     */
    internal fun <T> encodeTo(writer: SnowedWriter, serializer: SerializationStrategy<T>, value: T) {
        if (configuration.writeDocumentHeader) writer.writeDocumentHeader()
        val root = SnowedValueEncoder(EncodeContext(configuration, serializersModule, writer), ValuePath.Root)
        root.encodeSerializableValue(serializer, value)
        if (!root.written) throw SnowedEncodeException("${serializer.descriptor.serialName} produced no value")
    }

    /** Decodes a tree this format just parsed, so its byte arrays can be handed out without copying. */
    internal fun <T> decodeOwnedTree(deserializer: DeserializationStrategy<T>, value: SnowedValue): T =
        decode(deserializer, value, ownsTree = true)

    private fun <T> decode(deserializer: DeserializationStrategy<T>, value: SnowedValue, ownsTree: Boolean): T =
        try {
            SnowedValueDecoder(value, DecodeContext(configuration, serializersModule, ownsTree), ValuePath.Root)
                .decodeSerializableValue(deserializer)
        } catch (e: SerializationException) {
            throw e
        } catch (e: IllegalArgumentException) {
            // `require` failures from kotlinx (e.g. polymorphic lookups) or from a class's init
            // block mean the payload doesn't fit the model: report them as decode errors.
            throw SnowedDecodeException(e.message ?: "Invalid value for ${deserializer.descriptor.serialName}", e)
        }

    companion object {
        /**
         * The revision named by the Document Header at the start of [bytes] (§7.3), e.g. `1`
         * for Snowed 0.4, or `null` if [bytes] doesn't start with one (0.3 data, or a header
         * that was suppressed). Reads only the header; the rest of [bytes] isn't checked.
         * @throws SnowedDecodeException if the revision isn't a well-formed minimal varuint.
         */
        fun documentRevision(bytes: ByteArray): ULong? {
            if (bytes.isEmpty() || (bytes[0].toInt() and 0xFF) != SnowedReader.DOCUMENT_HEADER) return null
            val source = ArraySource(bytes)
            source.readByte()
            return try {
                Varuint.read(source)
            } catch (e: SnowedDecodeException) {
                throw SnowedDecodeException("Malformed Document Header revision: ${e.message}", e)
            }
        }
    }

    internal fun newWriter(sink: ByteSink) = SnowedWriter(sink, configuration.maxDepth, configuration.target)

    internal fun newReader(source: ByteSource) =
        SnowedReader(source, configuration.maxDepth, configuration.duplicateKeys)
}

/** Encodes [value] to Snowed bytes using the reified serializer. */
inline fun <reified T> SnowedFormat.encodeToByteArray(value: T): ByteArray =
    encodeToByteArray(serializersModule.serializer(), value)

/** Decodes a value of type [T] from Snowed [bytes] using the reified serializer. */
inline fun <reified T> SnowedFormat.decodeFromByteArray(bytes: ByteArray): T =
    decodeFromByteArray(serializersModule.serializer(), bytes)

/** Encodes [value] to a [SnowedValue] tree using the reified serializer. */
inline fun <reified T> SnowedFormat.encodeToSnowedValue(value: T): SnowedValue =
    encodeToSnowedValue(serializersModule.serializer(), value)

/** Decodes a value of type [T] from a [SnowedValue] tree using the reified serializer. */
inline fun <reified T> SnowedFormat.decodeFromSnowedValue(value: SnowedValue): T =
    decodeFromSnowedValue(serializersModule.serializer(), value)
