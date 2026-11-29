package io.snowed

import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.builtins.ByteArraySerializer
import kotlinx.serialization.descriptors.PolymorphicKind
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.SerialKind
import kotlinx.serialization.descriptors.StructureKind
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.encoding.CompositeDecoder.Companion.DECODE_DONE
import kotlinx.serialization.encoding.CompositeDecoder.Companion.UNKNOWN_NAME
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.modules.SerializersModule

/*
 * Decoding works on an already-parsed SnowedValue tree (SnowedReader enforces depth, UTF-8,
 * duplicate keys and Decimal syntax). Every value, at any depth, is delivered through a
 * SnowedValueDecoder, so scalars, nullability, special types and ByteArray behave the same at
 * the root, in lists, in maps and in object fields.
 *
 * The composite decoders implement CompositeDecoder directly rather than extending
 * AbstractDecoder, whose final decodeNullableSerializableElement would bypass them.
 */

/** Shared state for one decode call. */
internal class DecodeContext(
    val config: SnowedConfiguration,
    val serializersModule: SerializersModule,
    /** The tree was parsed for this call only, so its Binary payloads can be handed out uncopied. */
    val ownsTree: Boolean = false,
) {
    val keyNames = KeyNames(config.namingStrategy)
}

/** Location of a value in the document, built lazily for error messages: `$.items[3].name`. */
internal class ValuePath(private val parent: ValuePath?, private val segment: Any?) {
    override fun toString(): String = when {
        parent == null -> "$"
        segment is Int -> "$parent[$segment]"
        else -> "$parent.$segment"
    }

    fun child(segment: Any) = ValuePath(this, segment)

    companion object {
        val Root = ValuePath(null, null)
    }
}

private val byteArrayDescriptor = ByteArraySerializer().descriptor

/** Unsigned value classes that kotlinx serializes through `encodeInline`/`decodeInline`. */
internal enum class Unsigned(val serialName: String, val max: ULong) {
    UByte("kotlin.UByte", kotlin.UByte.MAX_VALUE.toULong()),
    UShort("kotlin.UShort", kotlin.UShort.MAX_VALUE.toULong()),
    UInt("kotlin.UInt", kotlin.UInt.MAX_VALUE.toULong()),
    ULong("kotlin.ULong", kotlin.ULong.MAX_VALUE);

    companion object {
        @OptIn(ExperimentalSerializationApi::class)
        fun of(descriptor: SerialDescriptor): Unsigned? =
            if (!descriptor.isInline) null else entries.firstOrNull { it.serialName == descriptor.serialName }
    }
}

// ── Value decoder ─────────────────────────────────────────────────────────────

/**
 * Decodes one [SnowedValue]. [discriminatorKey] is set when this value is the body of a
 * polymorphic object, so the class discriminator isn't reported as an unknown key.
 */
@OptIn(ExperimentalSerializationApi::class)
internal class SnowedValueDecoder(
    val value: SnowedValue,
    private val ctx: DecodeContext,
    private val path: ValuePath,
    private val discriminatorKey: String? = null,
) : Decoder {

    override val serializersModule: SerializersModule get() = ctx.serializersModule

    fun mismatch(expected: String): Nothing =
        throw SnowedDecodeException("Expected $expected at $path, got ${value.typeName}")

    inline fun <reified T : SnowedValue> valueAs(expected: String): T = value as? T ?: mismatch(expected)

    override fun decodeNotNullMark(): Boolean = value !is SnowedValue.Null
    override fun decodeNull(): Nothing? = if (value is SnowedValue.Null) null else mismatch("Null")

    override fun decodeBoolean(): Boolean = valueAs<SnowedValue.Bool>("Bool").value

    override fun decodeByte(): Byte   = signed(Byte.MIN_VALUE.toLong(), Byte.MAX_VALUE.toLong(), "Byte").toByte()
    override fun decodeShort(): Short = signed(Short.MIN_VALUE.toLong(), Short.MAX_VALUE.toLong(), "Short").toShort()
    override fun decodeInt(): Int     = signed(Int.MIN_VALUE.toLong(), Int.MAX_VALUE.toLong(), "Int").toInt()
    override fun decodeLong(): Long   = signed(Long.MIN_VALUE, Long.MAX_VALUE, "Long")

    /** Float64, Int64 and UInt64 are accepted, as in Swift. DateTime is not a number. */
    override fun decodeDouble(): Double = when (value) {
        is SnowedValue.Float64 -> value.value
        is SnowedValue.Int64   -> value.value.toDouble()
        is SnowedValue.UInt64  -> value.value.toDouble()
        else -> mismatch("Float64")
    }
    override fun decodeFloat(): Float = decodeDouble().toFloat()

    override fun decodeChar(): Char {
        val s = valueAs<SnowedValue.Str>("String").value
        if (s.length != 1) throw SnowedDecodeException("Expected a single-character String at $path, got ${s.length} chars")
        return s[0]
    }

    override fun decodeString(): String = valueAs<SnowedValue.Str>("String").value

    override fun decodeEnum(enumDescriptor: SerialDescriptor): Int {
        val name = valueAs<SnowedValue.Str>("String").value
        val index = enumDescriptor.getElementIndex(name)
        if (index == UNKNOWN_NAME)
            throw SnowedDecodeException("Unknown ${enumDescriptor.serialName} constant \"${name.take(60)}\" at $path")
        return index
    }

    override fun decodeInline(descriptor: SerialDescriptor): Decoder =
        Unsigned.of(descriptor)?.let { UnsignedDecoder(this, it) } ?: this

    override fun <T> decodeSerializableValue(deserializer: DeserializationStrategy<T>): T {
        if (deserializer.descriptor == byteArrayDescriptor) {
            @Suppress("UNCHECKED_CAST")
            val binary = valueAs<SnowedValue.Binary>("Binary")
            return (if (ctx.ownsTree) binary.data else binary.bytes) as T
        }
        return deserializer.deserialize(this)
    }

    override fun beginStructure(descriptor: SerialDescriptor): CompositeDecoder = when (descriptor.kind) {
        StructureKind.LIST -> ListDecoder(valueAs<SnowedValue.Array>("Array"), ctx, path)
        StructureKind.MAP -> MapDecoder(valueAs<SnowedValue.Object>("Object"), ctx, path)
        is PolymorphicKind -> PolymorphicDecoder(valueAs<SnowedValue.Object>("Object"), ctx, path)
        else -> ClassDecoder(valueAs<SnowedValue.Object>("Object"), ctx, path, discriminatorKey)
    }

    // ── Integer coercion (matches Swift's coerceToSignedInt / coerceToUnsignedInt) ──

    private fun signed(min: Long, max: Long, type: String): Long {
        val v: Long = when (value) {
            is SnowedValue.Int64 -> value.value
            is SnowedValue.UInt64 ->
                if (value.value > Long.MAX_VALUE.toULong()) overflow(value.value.toString(), type) else value.value.toLong()
            is SnowedValue.Float64 -> {
                val f = value.value
                // -2^63 is exactly representable; 2^63 (Long.MAX_VALUE.toDouble()) is not a Long.
                if (!f.isFinite() || f != kotlin.math.truncate(f) || f < -9.223372036854775808E18 || f >= 9.223372036854775808E18)
                    throw SnowedDecodeException("Float64 $f at $path can't be converted exactly to $type")
                f.toLong()
            }
            else -> mismatch("integer")
        }
        if (v < min || v > max) overflow(v.toString(), type)
        return v
    }

    /** Returns the unsigned value's bits, checked against [kind]'s range. */
    fun unsigned(kind: Unsigned): ULong {
        val v: ULong = when (value) {
            is SnowedValue.UInt64 -> value.value
            is SnowedValue.Int64 -> if (value.value < 0) overflow(value.value.toString(), kind.name) else value.value.toULong()
            is SnowedValue.Float64 -> {
                val f = value.value
                if (!f.isFinite() || f != kotlin.math.truncate(f) || f < 0.0 || f >= 1.8446744073709551616E19)
                    throw SnowedDecodeException("Float64 $f at $path can't be converted exactly to ${kind.name}")
                f.toULong()
            }
            else -> mismatch("unsigned integer")
        }
        if (v > kind.max) overflow(v.toString(), kind.name)
        return v
    }

    private fun overflow(raw: String, type: String): Nothing =
        throw SnowedDecodeException("Value $raw at $path is out of range for $type")
}

/** Decodes `ULong`/`UInt`/`UShort`/`UByte`, which kotlinx reads as their signed counterparts. */
private class UnsignedDecoder(
    private val inner: SnowedValueDecoder,
    private val kind: Unsigned,
) : Decoder by inner {
    override fun decodeLong(): Long   = inner.unsigned(kind).toLong()
    override fun decodeInt(): Int     = inner.unsigned(kind).toInt()
    override fun decodeShort(): Short = inner.unsigned(kind).toShort()
    override fun decodeByte(): Byte   = inner.unsigned(kind).toByte()
}

// ── Composite decoders ────────────────────────────────────────────────────────

@OptIn(ExperimentalSerializationApi::class)
internal abstract class SnowedCompositeDecoder(protected val ctx: DecodeContext) : CompositeDecoder {

    override val serializersModule: SerializersModule get() = ctx.serializersModule

    /** The decoder for element [index]. */
    protected abstract fun element(descriptor: SerialDescriptor, index: Int): Decoder

    override fun decodeBooleanElement(descriptor: SerialDescriptor, index: Int) = element(descriptor, index).decodeBoolean()
    override fun decodeByteElement(descriptor: SerialDescriptor, index: Int)    = element(descriptor, index).decodeByte()
    override fun decodeShortElement(descriptor: SerialDescriptor, index: Int)   = element(descriptor, index).decodeShort()
    override fun decodeIntElement(descriptor: SerialDescriptor, index: Int)     = element(descriptor, index).decodeInt()
    override fun decodeLongElement(descriptor: SerialDescriptor, index: Int)    = element(descriptor, index).decodeLong()
    override fun decodeFloatElement(descriptor: SerialDescriptor, index: Int)   = element(descriptor, index).decodeFloat()
    override fun decodeDoubleElement(descriptor: SerialDescriptor, index: Int)  = element(descriptor, index).decodeDouble()
    override fun decodeCharElement(descriptor: SerialDescriptor, index: Int)    = element(descriptor, index).decodeChar()
    override fun decodeStringElement(descriptor: SerialDescriptor, index: Int)  = element(descriptor, index).decodeString()

    override fun decodeInlineElement(descriptor: SerialDescriptor, index: Int): Decoder =
        element(descriptor, index).decodeInline(descriptor.getElementDescriptor(index))

    override fun <T> decodeSerializableElement(
        descriptor: SerialDescriptor,
        index: Int,
        deserializer: DeserializationStrategy<T>,
        previousValue: T?,
    ): T = element(descriptor, index).decodeSerializableValue(deserializer)

    override fun <T : Any> decodeNullableSerializableElement(
        descriptor: SerialDescriptor,
        index: Int,
        deserializer: DeserializationStrategy<T?>,
        previousValue: T?,
    ): T? {
        val element = element(descriptor, index)
        return if (element.decodeNotNullMark()) element.decodeSerializableValue(deserializer) else null
    }

    override fun endStructure(descriptor: SerialDescriptor) {}
}

/** A `@Serializable` class or object, from a Snowed Object. Field order on the wire doesn't matter. */
@OptIn(ExperimentalSerializationApi::class)
private class ClassDecoder(
    private val obj: SnowedValue.Object,
    ctx: DecodeContext,
    private val path: ValuePath,
    private val discriminatorKey: String?,
) : SnowedCompositeDecoder(ctx) {

    private var next = 0

    override fun decodeElementIndex(descriptor: SerialDescriptor): Int {
        val names = ctx.keyNames.of(descriptor)
        while (next < descriptor.elementsCount) {
            val i = next++
            val v = obj.entries[names[i]]
            if (v == null) {
                // Absent: keep the default if there is one; a nullable property without a
                // default becomes null (Swift omits nil optionals); otherwise kotlinx throws
                // MissingFieldException.
                if (!descriptor.isElementOptional(i) && descriptor.getElementDescriptor(i).isNullable) return i
                continue
            }
            if (ctx.config.coerceInputValues && descriptor.isElementOptional(i) &&
                shouldCoerce(descriptor.getElementDescriptor(i), v)) continue
            return i
        }
        return DECODE_DONE
    }

    private fun shouldCoerce(elementDescriptor: SerialDescriptor, v: SnowedValue): Boolean = when {
        v is SnowedValue.Null -> !elementDescriptor.isNullable
        elementDescriptor.kind == SerialKind.ENUM && v is SnowedValue.Str ->
            elementDescriptor.getElementIndex(v.value) == UNKNOWN_NAME
        else -> false
    }

    override fun element(descriptor: SerialDescriptor, index: Int): SnowedValueDecoder {
        val key = ctx.keyNames.of(descriptor)[index]
        return SnowedValueDecoder(obj.entries[key] ?: SnowedValue.Null, ctx, path.child(key))
    }

    override fun endStructure(descriptor: SerialDescriptor) {
        if (ctx.config.unknownKeys != UnknownKeyHandling.Error) return
        val known = ctx.keyNames.of(descriptor).toHashSet()
        for (key in obj.entries.keys) {
            if (key !in known && key != discriminatorKey)
                throw SnowedDecodeException("Unknown key \"$key\" at $path for ${descriptor.serialName}")
        }
    }
}

private class ListDecoder(
    private val array: SnowedValue.Array,
    ctx: DecodeContext,
    private val path: ValuePath,
) : SnowedCompositeDecoder(ctx) {

    private var next = 0

    override fun decodeCollectionSize(descriptor: SerialDescriptor): Int = array.elements.size

    override fun decodeElementIndex(descriptor: SerialDescriptor): Int =
        if (next < array.elements.size) next++ else DECODE_DONE

    override fun element(descriptor: SerialDescriptor, index: Int) =
        SnowedValueDecoder(array.elements[index], ctx, path.child(index))
}

/** `Map<K, V>` from a Snowed Object. Even indices are keys, odd indices values. */
private class MapDecoder(
    obj: SnowedValue.Object,
    ctx: DecodeContext,
    private val path: ValuePath,
) : SnowedCompositeDecoder(ctx) {

    private val entries = obj.entries.entries.toList()
    private var next = 0

    override fun decodeCollectionSize(descriptor: SerialDescriptor): Int = entries.size

    override fun decodeElementIndex(descriptor: SerialDescriptor): Int =
        if (next < entries.size * 2) next++ else DECODE_DONE

    override fun element(descriptor: SerialDescriptor, index: Int): Decoder {
        val (key, value) = entries[index / 2]
        return if (index % 2 == 0) MapKeyDecoder(key, ctx, path) else SnowedValueDecoder(value, ctx, path.child(key))
    }
}

/**
 * Polymorphic value with a flat discriminator: `{"type": "circle", "radius": 2.5}`.
 * Element 0 is the discriminator, element 1 is the same object decoded as the concrete class.
 */
private class PolymorphicDecoder(
    private val obj: SnowedValue.Object,
    ctx: DecodeContext,
    private val path: ValuePath,
) : SnowedCompositeDecoder(ctx) {

    private var next = 0
    private val key = ctx.config.classDiscriminator

    override fun decodeElementIndex(descriptor: SerialDescriptor): Int = if (next < 2) next++ else DECODE_DONE

    override fun element(descriptor: SerialDescriptor, index: Int): Decoder = when (index) {
        0 -> SnowedValueDecoder(
            obj.entries[key] ?: throw SnowedDecodeException("Missing class discriminator \"$key\" at $path"),
            ctx, path.child(key),
        )
        else -> SnowedValueDecoder(obj, ctx, path, discriminatorKey = key)
    }
}

// ── Map keys ──────────────────────────────────────────────────────────────────

/**
 * Decodes a map key (always a string on the wire) as the key type: `String`, `Char`, an enum,
 * an integer or unsigned integer (decimal text), or `Boolean` (`"true"`/`"false"`).
 */
@OptIn(ExperimentalSerializationApi::class)
private class MapKeyDecoder(
    private val key: String,
    private val ctx: DecodeContext,
    private val path: ValuePath,
) : Decoder {

    override val serializersModule: SerializersModule get() = ctx.serializersModule

    private fun invalid(type: String): Nothing =
        throw SnowedDecodeException("Map key \"${key.take(60)}\" at $path is not a valid $type")

    private fun integer(min: Long, max: Long, type: String): Long =
        key.toLongOrNull()?.takeIf { it in min..max } ?: invalid(type)

    override fun decodeNotNullMark() = true
    override fun decodeNull(): Nothing? = invalid("null")
    override fun decodeString() = key
    override fun decodeChar() = key.singleOrNull() ?: invalid("Char")
    override fun decodeBoolean() = key.toBooleanStrictOrNull() ?: invalid("Boolean")
    override fun decodeByte() = integer(Byte.MIN_VALUE.toLong(), Byte.MAX_VALUE.toLong(), "Byte").toByte()
    override fun decodeShort() = integer(Short.MIN_VALUE.toLong(), Short.MAX_VALUE.toLong(), "Short").toShort()
    override fun decodeInt() = integer(Int.MIN_VALUE.toLong(), Int.MAX_VALUE.toLong(), "Int").toInt()
    override fun decodeLong() = integer(Long.MIN_VALUE, Long.MAX_VALUE, "Long")
    override fun decodeFloat(): Float = invalid("Float (floating-point map keys aren't supported)")
    override fun decodeDouble(): Double = invalid("Double (floating-point map keys aren't supported)")

    override fun decodeEnum(enumDescriptor: SerialDescriptor): Int =
        enumDescriptor.getElementIndex(key).takeIf { it != UNKNOWN_NAME } ?: invalid(enumDescriptor.serialName)

    override fun decodeInline(descriptor: SerialDescriptor): Decoder {
        val kind = Unsigned.of(descriptor) ?: return this
        val v = key.toULongOrNull()?.takeIf { it <= kind.max } ?: invalid(kind.name)
        return object : Decoder by this {
            override fun decodeLong() = v.toLong()
            override fun decodeInt() = v.toInt()
            override fun decodeShort() = v.toShort()
            override fun decodeByte() = v.toByte()
        }
    }

    override fun beginStructure(descriptor: SerialDescriptor): CompositeDecoder =
        throw SnowedDecodeException("Map keys must be strings, enums, integers or Booleans, not ${descriptor.serialName}")
}
