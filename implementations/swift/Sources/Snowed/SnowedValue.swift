import Foundation

/// A type-erased representation of any value in the Snowed binary format.
///
/// Use this type when reading documents without a known schema, or when building
/// Snowed values dynamically. For typed encoding and decoding of Swift structs,
/// use ``SnowedEncoder`` and ``SnowedDecoder`` with `Codable` types instead.
///
/// - Note: This enum is intentionally not `@frozen`. Future versions of the Snowed
///   specification may introduce new type cases. Use `@unknown default` in exhaustive
///   switch statements to remain forward-compatible.
public enum SnowedValue {
    case null
    case bool(Bool)
    case int64(Int64)
    case uint64(UInt64)
    case float64(Double)
    case dateTime(Date)
    case binary(Data)
    case string(String)
    /// A decimal held as its canonical string, so any valid value round-trips exactly.
    /// Use ``SnowedDecimal/decimalValue`` to convert to Foundation's `Decimal`.
    case decimal(SnowedDecimal)
    case uuid(UUID)
    case array([SnowedValue])
    /// A map (0x41, spec §5.11.1): ordered key/value pairs whose keys may be any value.
    /// `Dictionary` values are written as this; `Codable` structs and classes as ``object(_:)``.
    case keyValueArray([SnowedKeyValuePair])
    /// A record (0x80): field names to values. Keys are written in NFC (§6.1).
    case object([String: SnowedValue])
}

/// One entry of a ``SnowedValue/keyValueArray(_:)``.
public struct SnowedKeyValuePair: Equatable {
    public var key: SnowedValue
    public var value: SnowedValue

    public init(key: SnowedValue, value: SnowedValue) {
        self.key = key
        self.value = value
    }
}

// MARK: - Equatable

extension SnowedValue: Equatable {
    public static func == (lhs: SnowedValue, rhs: SnowedValue) -> Bool {
        switch (lhs, rhs) {
        case (.null, .null):                       return true
        case let (.bool(l),    .bool(r)):          return l == r
        case let (.int64(l),   .int64(r)):         return l == r
        case let (.uint64(l),  .uint64(r)):        return l == r
        case let (.float64(l), .float64(r)):       return l == r
        case let (.dateTime(l),.dateTime(r)):      return l == r
        case let (.binary(l),  .binary(r)):        return l == r
        case let (.string(l),  .string(r)):        return l == r
        case let (.decimal(l), .decimal(r)):       return l == r
        case let (.uuid(l),    .uuid(r)):          return l == r
        case let (.array(l),   .array(r)):         return l == r
        case let (.keyValueArray(l), .keyValueArray(r)): return l == r
        case let (.object(l),  .object(r)):        return l == r
        default:                                    return false
        }
    }
}

// MARK: - SnowedDecimal

/// An arbitrary-precision decimal held as its canonical string (spec §5.9), matching the
/// Snowed Decimal type (0x92, or 0x12 in the fixed-length form) exactly.
///
/// Foundation's `Decimal` holds 38 significant digits with an exponent of −128 to 127, so it
/// can't represent every value another platform may send (Kotlin `BigDecimal`, Python
/// `Decimal`). Declare a property as `SnowedDecimal` to accept any value; decoding into
/// `Decimal` fails for a value it can't hold exactly rather than rounding it.
public struct SnowedDecimal: Hashable, Sendable, CustomStringConvertible {
    /// The canonical string: plain notation, no exponent, no trailing zeros, `"0"` for zero.
    public let value: String

    /// Parses plain decimal text (optional `-`, digits, optional `.` and digits) and
    /// canonicalizes it: `"001.50"` → `"1.5"`. Returns `nil` for anything else, including
    /// exponents, `"NaN"` and `"Infinity"`.
    public init?(_ text: String) {
        guard let canonical = canonicalDecimalText(text) else { return nil }
        value = canonical
    }

    /// Converts a Foundation `Decimal`. Returns `nil` for NaN, which Snowed can't represent.
    public init?(_ decimal: Decimal) {
        guard !decimal.isNaN else { return nil }
        value = canonicalDecimalString(decimal)
    }

    /// The value as Foundation's `Decimal`, or `nil` if `Decimal` can't hold it exactly
    /// (more than 38 significant digits, or an exponent outside −128 to 127).
    public var decimalValue: Decimal? {
        guard let d = Decimal(string: value), !d.isNaN, canonicalDecimalString(d) == value else { return nil }
        return d
    }

    public var description: String { value }
}

/// Outside Snowed (e.g. `JSONEncoder`), a `SnowedDecimal` is its canonical string.
extension SnowedDecimal: Codable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        let text = try c.decode(String.self)
        guard let d = SnowedDecimal(text) else {
            throw DecodingError.dataCorruptedError(in: c, debugDescription: "Invalid decimal \"\(text)\"")
        }
        self = d
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(value)
    }
}

// MARK: - Internal helpers

/// Plain decimal syntax (spec §5.9): optional `-`, 1+ digits, optionally `.` and 1+ digits.
internal func isPlainDecimal(_ s: String) -> Bool {
    var u = Substring(s).utf8[...]
    if u.first == UInt8(ascii: "-") { u = u.dropFirst() }
    let isDigit = { (b: UInt8) in b >= UInt8(ascii: "0") && b <= UInt8(ascii: "9") }
    let intPart = u.prefix(while: isDigit)
    guard !intPart.isEmpty else { return false }
    u = u.dropFirst(intPart.count)
    if u.isEmpty { return true }
    guard u.first == UInt8(ascii: ".") else { return false }
    u = u.dropFirst()
    return !u.isEmpty && u.allSatisfy(isDigit)
}

/// Canonical form of plain decimal text, or `nil` if it isn't plain decimal syntax.
internal func canonicalDecimalText(_ s: String) -> String? {
    guard isPlainDecimal(s) else { return nil }
    let negative = s.hasPrefix("-")
    let body = negative ? s.dropFirst() : Substring(s)
    let parts = body.split(separator: ".", omittingEmptySubsequences: false)
    var intPart = String(parts[0].drop(while: { $0 == "0" }))
    if intPart.isEmpty { intPart = "0" }
    var fracPart = parts.count > 1 ? String(parts[1]) : ""
    while fracPart.hasSuffix("0") { fracPart.removeLast() }
    let magnitude = fracPart.isEmpty ? intPart : intPart + "." + fracPart
    return negative && magnitude != "0" ? "-" + magnitude : magnitude
}

/// The NFC form of an object key (spec §6.1). Pure-ASCII keys are already NFC.
internal func normalizedKey(_ key: String) -> String {
    key.utf8.allSatisfy({ $0 < 0x80 }) ? key : key.precomposedStringWithCanonicalMapping
}

/// Returns the canonical Snowed string encoding of a `Decimal`.
///
/// Rules (per spec §5.9):
/// - Invariant `.` decimal separator.
/// - No exponent notation.
/// - No trailing zeros after the decimal point.
/// - No leading zeros before the decimal point (except `0.something`).
/// - Zero and negative zero both produce `"0"`.
///
/// - Precondition: `value` is not NaN (Snowed can't represent it; see ``SnowedDecimal``).
internal func canonicalDecimalString(_ value: Decimal) -> String {
    precondition(!value.isNaN, "NaN has no Snowed Decimal representation")
    if value.isZero { return "0" }

    // Decimal.description uses NSDecimalString internally, which produces plain
    // decimal notation (no exponents) with the invariant locale.
    var str = value.description

    if str == "-0" { return "0" }

    if str.contains(".") {
        while str.hasSuffix("0") { str.removeLast() }
        if str.hasSuffix(".")  { str.removeLast() }
    }

    return str
}
