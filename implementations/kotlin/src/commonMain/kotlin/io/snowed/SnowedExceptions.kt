package io.snowed

import kotlinx.serialization.SerializationException

/**
 * Base class for all Snowed serialization exceptions.
 *
 * Extends kotlinx's [SerializationException], so `catch (e: SerializationException)` catches
 * every failure from [SnowedFormat], including kotlinx's own (e.g. `MissingFieldException`).
 */
open class SnowedException(message: String, cause: Throwable? = null) : SerializationException(message, cause)

/** Thrown when encoding fails (e.g. an empty key or one over 255 bytes, a lone surrogate). */
class SnowedEncodeException(message: String, cause: Throwable? = null) : SnowedException(message, cause)

/** Thrown when decoding fails (e.g. invalid UTF-8, unexpected EOF, type mismatch, depth exceeded). */
class SnowedDecodeException(message: String, cause: Throwable? = null) : SnowedException(message, cause)
