package io.snowed

import java.text.Normalizer

internal actual fun platformNfc(s: String): String = Normalizer.normalize(s, Normalizer.Form.NFC)
