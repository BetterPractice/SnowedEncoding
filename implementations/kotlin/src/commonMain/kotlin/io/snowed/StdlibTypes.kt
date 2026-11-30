package io.snowed

import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlin.math.floor
import kotlin.math.roundToLong
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Instant
import kotlin.uuid.Uuid

/*
 * Kotlin standard-library types with a native Snowed type. kotlinx's own serializers write
 * them as Strings (lowercase hex UUID, ISO-8601 instant); Snowed recognizes those serializers
 * by descriptor and writes UUID (0x13) and DateTime (0x09) instead, matching Swift's UUID and
 * Date. A custom serializer for these types has its own descriptor and is left alone.
 */

internal val uuidDescriptor: SerialDescriptor = Uuid.serializer().descriptor
internal val instantDescriptor: SerialDescriptor = Instant.serializer().descriptor

/** Converts a [Uuid] to a [SnowedUuid]. Both hold the RFC 4122 big-endian halves. */
fun Uuid.toSnowedUuid(): SnowedUuid = toLongs { msb, lsb -> SnowedUuid(msb, lsb) }

/** Converts a [SnowedUuid] to a [Uuid]. */
fun SnowedUuid.toKotlinUuid(): Uuid = Uuid.fromLongs(mostSignificantBits, leastSignificantBits)

/**
 * Converts an [Instant] to a [SnowedDateTime], keeping sub-millisecond precision as the
 * fraction (about a microsecond for present-day dates; Float64 has 15–16 significant digits).
 */
fun Instant.toSnowedDateTime(): SnowedDateTime =
    SnowedDateTime(epochSeconds * 1000.0 + nanosecondsOfSecond / 1_000_000.0)

/**
 * Converts a [SnowedDateTime] to an [Instant], rounding down to the millisecond and keeping the
 * fraction as nanoseconds: `-1.5` ms is 1.5 ms before the epoch.
 * @throws IllegalArgumentException if the value is NaN, infinite, or outside [Instant]'s range.
 */
fun SnowedDateTime.toKotlinInstant(): Instant {
    val ms = millisSinceEpoch
    require(ms.isFinite()) { "DateTime $ms is not a finite instant" }
    val wholeMs = floor(ms)
    // Any Long millisecond count is within Instant's range (about ±1 billion years), so
    // checking the Long bounds is enough; beyond them toLong() would saturate silently.
    require(wholeMs >= Long.MIN_VALUE.toDouble() && wholeMs < Long.MAX_VALUE.toDouble()) {
        "DateTime $ms is outside Instant's range"
    }
    return Instant.fromEpochMilliseconds(wholeMs.toLong()) + ((ms - wholeMs) * 1_000_000.0).roundToLong().nanoseconds
}
