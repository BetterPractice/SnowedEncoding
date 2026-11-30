package io.snowed

/**
 * Decimal text rules (spec §5.9). Valid syntax: an optional `-`, one or more ASCII digits,
 * optionally a `.` followed by one or more digits. No exponent, no `+`, no bare `.5` or `5.`.
 */
internal object DecimalText {

    fun isValid(s: String): Boolean {
        var i = if (s.startsWith('-')) 1 else 0
        val intStart = i
        while (i < s.length && s[i] in '0'..'9') i++
        if (i == intStart) return false
        if (i == s.length) return true
        if (s[i] != '.') return false
        i++
        val fracStart = i
        while (i < s.length && s[i] in '0'..'9') i++
        return i > fracStart && i == s.length
    }

    /** Canonical form of a valid decimal string; returns null if [s] isn't valid syntax. */
    fun canonicalize(s: String): String? {
        if (!isValid(s)) return null
        val negative = s.startsWith('-')
        val body = if (negative) s.substring(1) else s
        val dot = body.indexOf('.')
        val intPart = (if (dot < 0) body else body.substring(0, dot)).trimStart('0').ifEmpty { "0" }
        val fracPart = if (dot < 0) "" else body.substring(dot + 1).trimEnd('0')
        val magnitude = if (fracPart.isEmpty()) intPart else "$intPart.$fracPart"
        return if (negative && magnitude != "0") "-$magnitude" else magnitude
    }

    fun isCanonical(s: String): Boolean = canonicalize(s) == s
}
