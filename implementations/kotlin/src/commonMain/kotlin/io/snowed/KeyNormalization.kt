package io.snowed

/** NFC form of [s] (Unicode Normalization Form C), using the platform's normalizer. */
internal expect fun platformNfc(s: String): String

/**
 * The NFC form of an object key (spec §6.1). Pure-ASCII keys, the common case, are already in
 * NFC and are returned without calling the normalizer.
 */
internal fun normalizeKey(key: String): String {
    for (c in key) if (c.code >= 0x80) return platformNfc(key)
    return key
}
