package io.snowed

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.builtins.ByteArraySerializer
import kotlinx.serialization.descriptors.PolymorphicKind
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.StructureKind
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule
import kotlin.time.Instant
import kotlin.uuid.Uuid

/*
 * Encoding streams: each value goes to the SnowedWriter the moment the serializer produces it,
 * and nothing is kept afterwards. A ByteArray is copied once, into the writer's sink. Keys are
 * written in the order the serializer produces them (declaration order for classes, iteration
 * order for maps); §5.12 makes order insignificant.
 *
 * Snowed containers end with a terminator rather than a length prefix, so nothing has to be
 * patched later. The consequence: if encoding fails part-way, the bytes before the failure
 * have already been written.
 */

/** Shared state for one encode call. */
internal class EncodeContext(
    val config: SnowedConfiguration,
    val serializersModule: SerializersModule,
    val writer: SnowedWriter,
) {
    private val keyNames = KeyNames(config.namingStrategy)
    private val keyBytes = HashMap<SerialDescriptor, Array<ByteArray>>()

    fun keyNames(descriptor: SerialDescriptor): Array<String> = keyNames.of(descriptor)

    /** UTF-8 keys for a class (already NFC), checked once per descriptor: valid (§6) and distinct. */
    fun keyBytes(descriptor: SerialDescriptor): Array<ByteArray> = keyBytes.getOrPut(descriptor) {
        val names = keyNames.of(descriptor)
        val seen = HashSet<String>()
        for (name in names) if (!seen.add(name)) throw SnowedEncodeException(
            "${descriptor.serialName} has two properties with the key \"$name\" after naming and NFC " +
                "normalization (check namingStrategy and @SnowedName)"
        )
        Array(names.size) { keyBytes(names[it]) }
    }
}

private val byteArrayDescriptor = ByteArraySerializer().descriptor

/** One value position. Each must receive exactly one value, so a key is never left without one. */
internal interface ValueSlot {
    val written: Boolean
}

/**
 * Encodes one value straight to the writer.
 *
 * [discriminator] (key to serial name) is set for the body of a polymorphic value: the body
 * must be a class or object, and the discriminator is written as its first key.
 */
@OptIn(ExperimentalSerializationApi::class)
internal class SnowedValueEncoder(
    private val ctx: EncodeContext,
    private val path: ValuePath,
    private val discriminator: Pair<String, String>? = null,
) : Encoder, SnowedEncoderFacade, ValueSlot {

    override val serializersModule: SerializersModule get() = ctx.serializersModule

    override var written = false
        private set

    private val w get() = ctx.writer

    private fun claim() {
        if (written) throw SnowedEncodeException("More than one value written at $path")
        written = true
    }

    /** Claims the slot for a scalar, which can't carry a polymorphic discriminator. */
    private fun scalar(): SnowedWriter {
        if (discriminator != null) notAnObject()
        claim()
        return w
    }

    private fun notAnObject(): Nothing = throw SnowedEncodeException(
        "Polymorphic value \"${discriminator!!.second}\" at $path must serialize as a class or object " +
            "to carry the \"${discriminator.first}\" discriminator"
    )

    override fun encodeSnowedValue(value: SnowedValue) = scalar().writeValue(value)

    override fun encodeNull()                 = scalar().writeNull()
    override fun encodeBoolean(value: Boolean) = scalar().writeBool(value)
    override fun encodeByte(value: Byte)       = scalar().writeInt64(value.toLong())
    override fun encodeShort(value: Short)     = scalar().writeInt64(value.toLong())
    override fun encodeInt(value: Int)         = scalar().writeInt64(value.toLong())
    override fun encodeLong(value: Long)       = scalar().writeInt64(value)
    override fun encodeFloat(value: Float)     = scalar().writeFloat64(value.toDouble())
    override fun encodeDouble(value: Double)   = scalar().writeFloat64(value)
    override fun encodeChar(value: Char)       = scalar().writeString(value.toString())
    override fun encodeString(value: String)   = scalar().writeString(value)

    override fun encodeEnum(enumDescriptor: SerialDescriptor, index: Int) =
        scalar().writeString(enumDescriptor.getElementName(index))

    fun encodeUnsigned(value: ULong) = scalar().writeUInt64(value)

    /** `ULong`, `UInt`, `UShort` and `UByte` are written as UInt64 (0x05), like Swift and Rust. */
    override fun encodeInline(descriptor: SerialDescriptor): Encoder =
        Unsigned.of(descriptor)?.let { UnsignedEncoder(this) } ?: this

    /** `ByteArray` is written as Binary (0x90, or 0x10 for target 0.3), copied once into the output. */
    override fun <T> encodeSerializableValue(serializer: SerializationStrategy<T>, value: T) {
        when (serializer.descriptor) {
            byteArrayDescriptor -> scalar().writeBinary(value as ByteArray)
            uuidDescriptor -> scalar().writeUuid((value as Uuid).toByteArray())
            instantDescriptor -> scalar().writeDateTime((value as Instant).toSnowedDateTime().millisSinceEpoch)
            else -> serializer.serialize(this, value)
        }
    }

    override fun beginStructure(descriptor: SerialDescriptor): CompositeEncoder {
        if (discriminator != null && (descriptor.kind == StructureKind.LIST || descriptor.kind == StructureKind.MAP))
            notAnObject()
        claim()
        return when (descriptor.kind) {
            StructureKind.LIST -> ListEncoder(ctx, path)
            StructureKind.MAP -> MapEncoder(ctx, path)
            is PolymorphicKind -> PolymorphicEncoder(ctx, path)
            else -> ClassEncoder(ctx, path, descriptor, discriminator)
        }
    }
}

private class UnsignedEncoder(private val inner: SnowedValueEncoder) : Encoder by inner {
    override fun encodeLong(value: Long)   = inner.encodeUnsigned(value.toULong())
    override fun encodeInt(value: Int)     = inner.encodeUnsigned(value.toUInt().toULong())
    override fun encodeShort(value: Short) = inner.encodeUnsigned(value.toUShort().toULong())
    override fun encodeByte(value: Byte)   = inner.encodeUnsigned(value.toUByte().toULong())
}

// ── Composite encoders ────────────────────────────────────────────────────────

@OptIn(ExperimentalSerializationApi::class)
internal abstract class SnowedCompositeEncoder(protected val ctx: EncodeContext) : CompositeEncoder {

    override val serializersModule: SerializersModule get() = ctx.serializersModule

    private var current: ValueSlot? = null
    protected abstract val path: ValuePath

    /** Writes whatever precedes element [index] (a key, for objects) and returns its encoder. */
    protected abstract fun open(descriptor: SerialDescriptor, index: Int): Encoder

    private fun element(descriptor: SerialDescriptor, index: Int): Encoder {
        checkPreviousWritten()
        return open(descriptor, index).also { current = it as? ValueSlot }
    }

    /** A serializer that writes a key and then no value would corrupt the output. */
    protected fun checkPreviousWritten() {
        val slot = current ?: return
        if (!slot.written) throw SnowedEncodeException("A serializer wrote no value at $path")
        current = null
    }

    /** Called for a `null` element. */
    protected open fun encodeNullElement(descriptor: SerialDescriptor, index: Int) =
        element(descriptor, index).encodeNull()

    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int) = ctx.config.encodeDefaults

    override fun encodeBooleanElement(descriptor: SerialDescriptor, index: Int, value: Boolean) = element(descriptor, index).encodeBoolean(value)
    override fun encodeByteElement(descriptor: SerialDescriptor, index: Int, value: Byte)       = element(descriptor, index).encodeByte(value)
    override fun encodeShortElement(descriptor: SerialDescriptor, index: Int, value: Short)     = element(descriptor, index).encodeShort(value)
    override fun encodeIntElement(descriptor: SerialDescriptor, index: Int, value: Int)         = element(descriptor, index).encodeInt(value)
    override fun encodeLongElement(descriptor: SerialDescriptor, index: Int, value: Long)       = element(descriptor, index).encodeLong(value)
    override fun encodeFloatElement(descriptor: SerialDescriptor, index: Int, value: Float)     = element(descriptor, index).encodeFloat(value)
    override fun encodeDoubleElement(descriptor: SerialDescriptor, index: Int, value: Double)   = element(descriptor, index).encodeDouble(value)
    override fun encodeCharElement(descriptor: SerialDescriptor, index: Int, value: Char)       = element(descriptor, index).encodeChar(value)
    override fun encodeStringElement(descriptor: SerialDescriptor, index: Int, value: String)   = element(descriptor, index).encodeString(value)

    override fun encodeInlineElement(descriptor: SerialDescriptor, index: Int): Encoder =
        element(descriptor, index).encodeInline(descriptor.getElementDescriptor(index))

    override fun <T> encodeSerializableElement(
        descriptor: SerialDescriptor,
        index: Int,
        serializer: SerializationStrategy<T>,
        value: T,
    ) = element(descriptor, index).encodeSerializableValue(serializer, value)

    override fun <T : Any> encodeNullableSerializableElement(
        descriptor: SerialDescriptor,
        index: Int,
        serializer: SerializationStrategy<T>,
        value: T?,
    ) {
        if (value == null) encodeNullElement(descriptor, index)
        else element(descriptor, index).encodeSerializableValue(serializer, value)
    }

    final override fun endStructure(descriptor: SerialDescriptor) {
        checkPreviousWritten()
        end()
    }

    protected abstract fun end()
}

private class ClassEncoder(
    ctx: EncodeContext,
    override val path: ValuePath,
    descriptor: SerialDescriptor,
    discriminator: Pair<String, String>?,
) : SnowedCompositeEncoder(ctx) {

    init {
        ctx.keyBytes(descriptor) // validates every key before anything of this object is written
        ctx.writer.writeObjectBegin()
        if (discriminator != null) {
            val (key, serialName) = discriminator
            if (normalizeKey(key) in ctx.keyNames(descriptor)) throw SnowedEncodeException(
                "${descriptor.serialName} has a property with the same key as the class discriminator \"$key\""
            )
            ctx.writer.writeKey(key)
            ctx.writer.writeString(serialName)
        }
    }

    override fun open(descriptor: SerialDescriptor, index: Int): Encoder {
        ctx.writer.writeKeyBytes(ctx.keyBytes(descriptor)[index])
        return SnowedValueEncoder(ctx, path.child(ctx.keyNames(descriptor)[index]))
    }

    override fun encodeNullElement(descriptor: SerialDescriptor, index: Int) {
        if (ctx.config.explicitNulls) super.encodeNullElement(descriptor, index)
    }

    override fun end() = ctx.writer.writeObjectEnd()
}

private class ListEncoder(ctx: EncodeContext, override val path: ValuePath) : SnowedCompositeEncoder(ctx) {

    init { ctx.writer.writeArrayBegin() }

    override fun open(descriptor: SerialDescriptor, index: Int): Encoder = SnowedValueEncoder(ctx, path.child(index))

    override fun end() = ctx.writer.writeArrayEnd()
}

/**
 * `Map<K, V>` as a Key-Value Array (0x41, §5.11.1): each entry is a pair Object `{k, v}`.
 * Keys are encoded as ordinary values, so they keep their type (no string conversion, no NFC).
 * kotlinx sends even indices for keys and odd indices for values.
 */
private class MapEncoder(ctx: EncodeContext, override val path: ValuePath) : SnowedCompositeEncoder(ctx) {

    init { ctx.writer.writeKeyValueArrayBegin() }

    private var pairOpen = false

    override fun open(descriptor: SerialDescriptor, index: Int): Encoder {
        val w = ctx.writer
        return if (index % 2 == 0) {
            if (pairOpen) w.writeObjectEnd()
            w.writePairKey()
            pairOpen = true
            SnowedValueEncoder(ctx, path.child(index / 2).child("k"))
        } else {
            w.writePairValueKey()
            SnowedValueEncoder(ctx, path.child(index / 2).child("v"))
        }
    }

    override fun end() {
        if (pairOpen) ctx.writer.writeObjectEnd()
        ctx.writer.writeArrayEnd()
    }
}

/**
 * Polymorphic value with a flat discriminator: `{"type": "circle", "radius": 2.5}`.
 * kotlinx sends the serial name as element 0 and the value as element 1. Element 0 writes
 * nothing; the class body writes the discriminator as its first key.
 */
private class PolymorphicEncoder(ctx: EncodeContext, override val path: ValuePath) : SnowedCompositeEncoder(ctx) {

    private var serialName: String? = null

    override fun open(descriptor: SerialDescriptor, index: Int): Encoder = when (index) {
        0 -> TypeNameEncoder(ctx) { serialName = it }
        else -> SnowedValueEncoder(
            ctx, path,
            discriminator = ctx.config.classDiscriminator to
                (serialName ?: throw SnowedEncodeException("Polymorphic value written before its type name")),
        )
    }

    override fun end() {}
}

/** Captures the polymorphic type name (element 0) without writing it. */
@OptIn(ExperimentalSerializationApi::class)
private class TypeNameEncoder(
    private val ctx: EncodeContext,
    private val sink: (String) -> Unit,
) : Encoder, ValueSlot {
    override val serializersModule: SerializersModule get() = ctx.serializersModule
    override var written = false
        private set

    override fun encodeString(value: String) { written = true; sink(value) }

    private fun unexpected(): Nothing = throw SnowedEncodeException("Polymorphic type name must be a String")
    override fun encodeBoolean(value: Boolean) = unexpected()
    override fun encodeByte(value: Byte) = unexpected()
    override fun encodeShort(value: Short) = unexpected()
    override fun encodeInt(value: Int) = unexpected()
    override fun encodeLong(value: Long) = unexpected()
    override fun encodeFloat(value: Float) = unexpected()
    override fun encodeDouble(value: Double) = unexpected()
    override fun encodeChar(value: Char) = unexpected()
    override fun encodeNull() = unexpected()
    override fun encodeEnum(enumDescriptor: SerialDescriptor, index: Int) = unexpected()
    override fun encodeInline(descriptor: SerialDescriptor): Encoder = unexpected()
    override fun beginStructure(descriptor: SerialDescriptor): CompositeEncoder = unexpected()
}
