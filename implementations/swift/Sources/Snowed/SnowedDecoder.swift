import Foundation

// MARK: - Public API

/// Decodes `Codable` values from Snowed binary data.
///
/// Usage mirrors `JSONDecoder`:
/// ```swift
/// let decoder = SnowedDecoder()
/// let value = try decoder.decode(MyType.self, from: data)
/// ```
///
/// When decoding numeric types, sane cross-type conversions are attempted
/// (e.g. a Snowed Int64 can be decoded as `Int32` if the value fits).
/// `Date`, `Data`, `Decimal` and `UUID` are always decoded from their native
/// Snowed types, at the root as well as inside containers, and are not subject
/// to general numeric coercion.
///
/// Every revision of the format is read the same way: documents with or without
/// a Document Header (spec §7.3), and Binary, String, Decimal and UUID in either
/// the varuint form (0x90–0x93) or the fixed-length form of 0.3 (0x10–0x13), in
/// any mix. Reserved type bytes (0xB0–0xDF, 0xF0–0xFD), Vector element types
/// (0xE0–0xEF) and a Document Header anywhere but before the root value are
/// decoding errors (§4.5). Use ``documentRevision(of:)`` to read the header.
public final class SnowedDecoder {

    /// Contextual user info passed to decoding containers.
    public var userInfo: [CodingUserInfoKey: Any] = [:]

    /// The maximum nesting depth of Arrays and Objects (spec §7.2). The root
    /// container counts as depth 1; scalars don't count. Exceeding it is a
    /// decode error. Defaults to 64.
    public var maxDepth: Int = 64

    public init() {}

    /// Decodes a `Codable` value from Snowed binary data.
    public func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        var parser = _SnowedParser(data: data, maxDepth: maxDepth)
        let value = try parser.parseRoot()
        return try decodeTyped(value, as: type, codingPath: [], userInfo: userInfo)
    }

    /// Parses Snowed binary data into a ``SnowedValue`` without going through
    /// the `Codable` system.
    public func decode(from data: Data) throws -> SnowedValue {
        var parser = _SnowedParser(data: data, maxDepth: maxDepth)
        return try parser.parseRoot()
    }

    /// The format revision named by the document's Document Header (spec §7.3), or `nil` if
    /// the document has none (e.g. data written for target 0.3, or with the header suppressed).
    ///
    /// Only the header is read, not the root value; use it alongside ``decode(_:from:)`` to
    /// decide, say, whether stored data should be rewritten. Revision 1 is format 0.4. The
    /// revision never changes how a document is decoded: every revision is accepted.
    ///
    /// - Throws: `DecodingError` if the revision isn't a well-formed minimal varuint, or if
    ///   no root value follows the header.
    public func documentRevision(of data: Data) throws -> UInt64? {
        // A header is at most 11 bytes (0xFE and a 10-byte varuint), plus 1 to see a root value.
        var parser = _SnowedParser(data: data.prefix(12), maxDepth: maxDepth)
        try parser.parseHeader()
        try parser.requireRootValue()
        return parser.revision
    }
}

// MARK: - Parser

private struct _SnowedParser {
    private let bytes: [UInt8]
    private var offset: Int = 0
    private let maxDepth: Int
    private var depth: Int = 0

    init(data: Data, maxDepth: Int) {
        self.bytes = Array(data)
        self.maxDepth = maxDepth
    }

    /// The revision named by the Document Header (§7.3), or `nil` if the document has none.
    /// Set by ``parseHeader()``.
    private(set) var revision: UInt64?

    mutating func parseRoot() throws -> SnowedValue {
        try parseHeader()
        try requireRootValue()
        let value = try parseNext()
        guard offset == bytes.count else {
            throw corrupted("Unexpected trailing bytes after the root value")
        }
        return value
    }

    /// Reads an optional Document Header (§7.3): `0xFE` and a minimal varuint revision. Any
    /// revision is accepted and never changes how the root value is parsed. A header must be
    /// followed by a root value; a second `0xFE` there is rejected by ``parseValue(typeByte:)``.
    mutating func parseHeader() throws {
        guard offset < bytes.count, bytes[offset] == 0xFE else { return }
        offset += 1
        revision = try readVaruint(what: "Document Header revision")
    }

    /// Throws if the input ends where the root value should start.
    func requireRootValue() throws {
        guard offset < bytes.count else {
            throw corrupted(revision == nil ? "Empty input: no root value" : "Document Header is not followed by a root value")
        }
    }

    // MARK: Read primitives

    mutating func readByte() throws -> UInt8 {
        guard offset < bytes.count else { throw unexpectedEnd() }
        defer { offset += 1 }
        return bytes[offset]
    }

    mutating func readLE64() throws -> UInt64 {
        guard bytes.count - offset >= 8 else { throw unexpectedEnd() }
        let b = bytes
        let i = offset
        offset += 8
        return UInt64(b[i])
             | UInt64(b[i+1]) << 8
             | UInt64(b[i+2]) << 16
             | UInt64(b[i+3]) << 24
             | UInt64(b[i+4]) << 32
             | UInt64(b[i+5]) << 40
             | UInt64(b[i+6]) << 48
             | UInt64(b[i+7]) << 56
    }

    mutating func readBytes(_ count: Int) throws -> Data {
        guard count >= 0, count <= bytes.count - offset else { throw unexpectedEnd() }
        defer { offset += count }
        return Data(bytes[offset ..< offset + count])
    }

    // MARK: Value parsing

    mutating func parseNext() throws -> SnowedValue {
        let typeByte = try readByte()
        return try parseValue(typeByte: typeByte)
    }

    mutating func parseValue(typeByte: UInt8) throws -> SnowedValue {
        switch typeByte {

        // ── Null family (0x00–0x03) ──────────────────────────────────────────
        case 0x00, 0x01:
            return .null

        case 0x02: return .bool(false)
        case 0x03: return .bool(true)

        // ── Int family (0x04–0x07) ───────────────────────────────────────────
        case 0x04:
            return .int64(Int64(bitPattern: try readLE64()))
        case 0x05:
            return .uint64(try readLE64())
        case 0x06, 0x07:                                    // unknown Int subtypes
            return .int64(Int64(bitPattern: try readLE64()))

        // ── Float family (0x08–0x0F) ─────────────────────────────────────────
        case 0x08:
            return .float64(Double(bitPattern: try readLE64()))
        case 0x09:
            let ms = Double(bitPattern: try readLE64())
            return .dateTime(Date(timeIntervalSince1970: ms / 1000.0))
        case 0x0A ... 0x0F:                                 // unknown Float subtypes
            return .float64(Double(bitPattern: try readLE64()))

        // ── Binary family, fixed-length form (0x10–0x3F, §5.7.1) ─────────────
        case 0x10 ... 0x3F:
            return try binaryFamily(subtype: typeByte - 0x10, payload: try readFixedLengthPayload())

        // ── Key-Value Array (0x41), a defined Array subtype ──────────────────
        case 0x41:
            try enterContainer()
            defer { depth -= 1 }
            return .keyValueArray(try readKeyValuePairs())

        // ── Array family (0x40–0x7F) ─────────────────────────────────────────
        case 0x40 ... 0x7F:
            try enterContainer()
            defer { depth -= 1 }
            return .array(try readArrayElements())

        // ── Object family (0x80–0x8F) ────────────────────────────────────────
        case 0x80 ... 0x8F:
            try enterContainer()
            defer { depth -= 1 }
            return .object(try readObjectPairs())

        // ── Binary family, varuint form (0x90–0xAF, §5.7) ────────────────────
        // 0x94 is Vector (§5.14), still a draft: like any unknown subtype it reads as Binary.
        case 0x90 ... 0xAF:
            return try binaryFamily(subtype: typeByte - 0x90, payload: try readVaruintPayload())

        // ── Reserved, Vector element types and Document Header (§4.5, §7.3) ──
        case 0xB0 ... 0xDF, 0xF0 ... 0xFD:
            throw corrupted("Reserved type byte \(hexByte(typeByte)) (§4.5)")
        case 0xE0 ... 0xEF:
            throw corrupted("Vector element type byte \(hexByte(typeByte)) outside a Vector (§4.5)")
        case 0xFE:
            throw corrupted("Document Header (0xFE) is only allowed once, before the root value (§7.3)")

        // ── Sentinel (0xFF) ──────────────────────────────────────────────────
        case 0xFF:
            throw corrupted("Unexpected Sentinel (0xFF) in value position")

        default:
            // UInt8 is fully covered above (0x00–0xFF), but the compiler requires
            // a default clause. This path is unreachable.
            throw corrupted("Unhandled type byte \(hexByte(typeByte))")
        }
    }

    private mutating func enterContainer() throws {
        guard depth < maxDepth else {
            throw corrupted("Nesting depth exceeds the maximum of \(maxDepth)")
        }
        depth += 1
    }

    /// A Binary-family value (§5.7–§5.10) from its subtype (the type byte's offset from 0x10 or
    /// 0x90) and payload. Both forms decode identically (§5.7.1); unknown subtypes are Binary.
    private func binaryFamily(subtype: UInt8, payload data: Data) throws -> SnowedValue {
        switch subtype {
        case 1:
            guard let s = String(data: data, encoding: .utf8) else {
                throw corrupted("Invalid UTF-8 in String value")
            }
            return .string(s)
        case 2:
            guard let s = String(data: data, encoding: .utf8), let d = SnowedDecimal(s) else {
                throw corrupted("Invalid Decimal string")
            }
            return .decimal(d)
        case 3:
            guard data.count == 16 else {
                throw corrupted("UUID payload must be exactly 16 bytes, got \(data.count)")
            }
            let uuid = data.withUnsafeBytes { UUID(uuid: $0.load(as: uuid_t.self)) }
            return .uuid(uuid)
        default:
            return .binary(data)
        }
    }

    /// A minimal varuint (§3.3).
    private mutating func readVaruint(what: String) throws -> UInt64 {
        do {
            return try Varuint.read(bytes, at: &offset)
        } catch Varuint.ReadError.truncated {
            throw unexpectedEnd()
        } catch Varuint.ReadError.overflow {
            throw corrupted("\(what) varuint overflows 64 bits")
        } catch {
            throw corrupted("\(what) varuint is not minimally encoded")
        }
    }

    /// Payload of the varuint Binary family (0x90–0xAF): a minimal varuint length, then the bytes.
    private mutating func readVaruintPayload() throws -> Data {
        try readPayload(length: try readVaruint(what: "Binary length"))
    }

    /// Payload of the fixed-length Binary family (0x10–0x3F): an 8-byte LE length, then the bytes.
    private mutating func readFixedLengthPayload() throws -> Data {
        try readPayload(length: try readLE64())
    }

    private mutating func readPayload(length len: UInt64) throws -> Data {
        guard len <= Int.max else { throw corrupted("Binary/String length exceeds platform maximum") }
        return try readBytes(Int(len))
    }

    private mutating func readArrayElements() throws -> [SnowedValue] {
        var elements: [SnowedValue] = []
        while true {
            let next = try readByte()
            if next == 0xFF { break }
            elements.append(try parseValue(typeByte: next))
        }
        return elements
    }

    /// Pairs of a Key-Value Array (§5.11.1): each element is an Object with exactly `k` and `v`,
    /// and no two keys are equal. Keys are compared by their encoded bytes, which compares
    /// floats by bit pattern and objects regardless of key order.
    private mutating func readKeyValuePairs() throws -> [SnowedKeyValuePair] {
        var pairs: [SnowedKeyValuePair] = []
        var seen = Set<[UInt8]>()
        while true {
            let next = try readByte()
            if next == 0xFF { break }
            guard case .object(let o) = try parseValue(typeByte: next),
                  o.count == 2, let k = o["k"], let v = o["v"] else {
                throw corrupted("Key-Value Array element \(pairs.count) must be an Object with exactly the keys k and v")
            }
            guard seen.insert(try keyIdentity(k)).inserted else {
                throw corrupted("Key-Value Array has two pairs with the same key")
            }
            pairs.append(SnowedKeyValuePair(key: k, value: v))
        }
        return pairs
    }

    private mutating func readObjectPairs() throws -> [String: SnowedValue] {
        var dict: [String: SnowedValue] = [:]
        // Raw bytes of each key seen. Swift's String equality already treats NFC and NFD
        // forms as equal, so the dictionary would merge them silently; comparing raw bytes
        // tells a real duplicate (last one wins) from a normalization collision (§6.1).
        var rawKeys: [String: Data] = [:]
        while true {
            let keyLen = try readByte()
            if keyLen == 0x00 { break }                     // zero-length key terminates
            let keyData = try readBytes(Int(keyLen))
            guard let raw = String(data: keyData, encoding: .utf8) else {
                throw corrupted("Invalid UTF-8 in object key")
            }
            let key = normalizedKey(raw)
            let valueTypeByte = try readByte()
            if valueTypeByte == 0xFF { break }              // Sentinel in value position terminates
            if key.utf8.count > 255 {                       // NFC can lengthen a key (§6.1)
                throw corrupted("Object key is \(key.utf8.count) bytes after NFC normalization, over the 255-byte limit")
            }
            if let earlier = rawKeys[key], earlier != keyData {
                throw corrupted("Two object keys are both \"\(key)\" after NFC normalization (§6.1)")
            }
            rawKeys[key] = keyData
            dict[key] = try parseValue(typeByte: valueTypeByte)
        }
        return dict
    }

    // MARK: Error helpers

    private func hexByte(_ b: UInt8) -> String {
        "0x" + String(b, radix: 16, uppercase: true)
    }

    private func unexpectedEnd() -> DecodingError {
        corrupted("Unexpected end of Snowed data")
    }

    private func corrupted(_ message: String) -> DecodingError {
        DecodingError.dataCorrupted(
            DecodingError.Context(codingPath: [], debugDescription: message)
        )
    }
}

/// Bytes that identify a key for duplicate detection and map-entry ordering: its canonical
/// 0.4 encoding without a header. Both Binary forms decode to the same value, so they share
/// an identity, and output order doesn't depend on the encoding target.
func keyIdentity(_ key: SnowedValue) throws -> [UInt8] {
    try serializeDocument(key, maxDepth: Int.max, target: .v0_4, header: false)
}

/// A record read from either form (§5.11.1): an Object, or a Key-Value Array whose keys are
/// all Strings, normalized to NFC. Keys equal after NFC are an error.
func recordFields(_ value: SnowedValue, codingPath: [CodingKey]) throws -> [String: SnowedValue] {
    func fail(_ message: String) -> DecodingError {
        DecodingError.typeMismatch([String: Any].self, DecodingError.Context(codingPath: codingPath, debugDescription: message))
    }
    switch value {
    case .object(let d):
        return d
    case .keyValueArray(let pairs):
        var d: [String: SnowedValue] = [:]
        for (i, pair) in pairs.enumerated() {
            guard case .string(let raw) = pair.key else {
                throw fail("Key-Value Array read as a record: key \(i) is not a String")
            }
            let key = normalizedKey(raw)
            // Swift String equality is canonical, so NFC and NFD forms find each other here.
            guard d.updateValue(pair.value, forKey: key) == nil else {
                throw fail("Key-Value Array read as a record: two keys are \"\(key)\" after NFC normalization")
            }
        }
        return d
    default:
        throw fail("Expected object")
    }
}

// MARK: - Internal decoder

final class _SnowedDecoder: Decoder {
    let value: SnowedValue
    var codingPath: [CodingKey]
    var userInfo: [CodingUserInfoKey: Any]

    init(value: SnowedValue, codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) {
        self.value = value
        self.codingPath = codingPath
        self.userInfo = userInfo
    }

    func container<Key: CodingKey>(keyedBy type: Key.Type) throws -> KeyedDecodingContainer<Key> {
        let dict = try recordFields(value, codingPath: codingPath)
        return KeyedDecodingContainer(
            _SnowedKeyedDecodingContainer(dict: dict, codingPath: codingPath, userInfo: userInfo)
        )
    }

    func unkeyedContainer() throws -> UnkeyedDecodingContainer {
        guard case .array(let elements) = value else {
            throw typeMismatch([Any].self, "Expected array")
        }
        return _SnowedUnkeyedDecodingContainer(elements: elements, codingPath: codingPath, userInfo: userInfo)
    }

    func singleValueContainer() throws -> SingleValueDecodingContainer {
        _SnowedSingleValueDecodingContainer(value: value, codingPath: codingPath, userInfo: userInfo)
    }

    private func typeMismatch(_ type: Any.Type, _ message: String) -> DecodingError {
        DecodingError.typeMismatch(type, DecodingError.Context(codingPath: codingPath, debugDescription: message))
    }
}

// MARK: - Numeric coercion helpers

private func coerceToSignedInt<T: FixedWidthInteger & SignedInteger>(
    _ value: SnowedValue,
    as type: T.Type,
    codingPath: [CodingKey]
) throws -> T {
    func overflow(_ raw: Any) -> DecodingError {
        DecodingError.dataCorrupted(DecodingError.Context(
            codingPath: codingPath,
            debugDescription: "Value \(raw) overflows \(T.self)"
        ))
    }
    switch value {
    case .int64(let i):
        guard let r = T(exactly: i) else { throw overflow(i) }
        return r
    case .uint64(let u):
        guard let r = T(exactly: u) else { throw overflow(u) }
        return r
    case .float64(let f):
        guard !f.isNaN, !f.isInfinite, f == f.rounded(.towardZero),
              f >= Double(T.min), f <= Double(T.max),
              let r = T(exactly: Int64(f)) else {
            throw DecodingError.typeMismatch(T.self, DecodingError.Context(
                codingPath: codingPath,
                debugDescription: "Float64 \(f) cannot be losslessly converted to \(T.self)"
            ))
        }
        return r
    default:
        throw DecodingError.typeMismatch(T.self, DecodingError.Context(
            codingPath: codingPath, debugDescription: "Expected integer, got \(value)"
        ))
    }
}

private func coerceToUnsignedInt<T: FixedWidthInteger & UnsignedInteger>(
    _ value: SnowedValue,
    as type: T.Type,
    codingPath: [CodingKey]
) throws -> T {
    func overflow(_ raw: Any) -> DecodingError {
        DecodingError.dataCorrupted(DecodingError.Context(
            codingPath: codingPath,
            debugDescription: "Value \(raw) overflows \(T.self)"
        ))
    }
    switch value {
    case .uint64(let u):
        guard let r = T(exactly: u) else { throw overflow(u) }
        return r
    case .int64(let i):
        guard i >= 0, let r = T(exactly: i) else { throw overflow(i) }
        return r
    case .float64(let f):
        guard !f.isNaN, !f.isInfinite, f >= 0, f == f.rounded(.towardZero),
              f <= Double(T.max),
              let r = T(exactly: UInt64(f)) else {
            throw DecodingError.typeMismatch(T.self, DecodingError.Context(
                codingPath: codingPath,
                debugDescription: "Float64 \(f) cannot be losslessly converted to \(T.self)"
            ))
        }
        return r
    default:
        throw DecodingError.typeMismatch(T.self, DecodingError.Context(
            codingPath: codingPath, debugDescription: "Expected unsigned integer, got \(value)"
        ))
    }
}

private func coerceToDouble(_ value: SnowedValue, codingPath: [CodingKey]) throws -> Double {
    switch value {
    case .float64(let f): return f
    case .int64(let i):   return Double(i)
    case .uint64(let u):  return Double(u)
    default:
        throw DecodingError.typeMismatch(Double.self, DecodingError.Context(
            codingPath: codingPath, debugDescription: "Expected Float64, got \(value)"
        ))
    }
}

// MARK: - Keyed decoding container

private struct _SnowedKeyedDecodingContainer<Key: CodingKey>: KeyedDecodingContainerProtocol {
    let dict: [String: SnowedValue]
    var codingPath: [CodingKey]
    let userInfo: [CodingUserInfoKey: Any]
    var allKeys: [Key] { dict.keys.compactMap { Key(stringValue: $0) } }

    func contains(_ key: Key) -> Bool { dict[key.stringValue] != nil }

    private func require(_ key: Key) throws -> SnowedValue {
        guard let v = dict[key.stringValue] else {
            throw DecodingError.keyNotFound(key, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Key '\(key.stringValue)' not found"
            ))
        }
        return v
    }

    private func path(_ key: Key) -> [CodingKey] { codingPath + [key] }

    func decodeNil(forKey key: Key) throws -> Bool {
        guard let v = dict[key.stringValue] else { return true }
        return v == .null
    }

    func decode(_ type: Bool.Type,   forKey key: Key) throws -> Bool {
        guard case .bool(let b) = try require(key) else {
            throw DecodingError.typeMismatch(Bool.self, DecodingError.Context(
                codingPath: path(key), debugDescription: "Expected Bool"
            ))
        }
        return b
    }

    func decode(_ type: Int.Type,    forKey key: Key) throws -> Int    { try coerceToSignedInt(try require(key), as: Int.self,    codingPath: path(key)) }
    func decode(_ type: Int8.Type,   forKey key: Key) throws -> Int8   { try coerceToSignedInt(try require(key), as: Int8.self,   codingPath: path(key)) }
    func decode(_ type: Int16.Type,  forKey key: Key) throws -> Int16  { try coerceToSignedInt(try require(key), as: Int16.self,  codingPath: path(key)) }
    func decode(_ type: Int32.Type,  forKey key: Key) throws -> Int32  { try coerceToSignedInt(try require(key), as: Int32.self,  codingPath: path(key)) }
    func decode(_ type: Int64.Type,  forKey key: Key) throws -> Int64  { try coerceToSignedInt(try require(key), as: Int64.self,  codingPath: path(key)) }
    func decode(_ type: UInt.Type,   forKey key: Key) throws -> UInt   { try coerceToUnsignedInt(try require(key), as: UInt.self,   codingPath: path(key)) }
    func decode(_ type: UInt8.Type,  forKey key: Key) throws -> UInt8  { try coerceToUnsignedInt(try require(key), as: UInt8.self,  codingPath: path(key)) }
    func decode(_ type: UInt16.Type, forKey key: Key) throws -> UInt16 { try coerceToUnsignedInt(try require(key), as: UInt16.self, codingPath: path(key)) }
    func decode(_ type: UInt32.Type, forKey key: Key) throws -> UInt32 { try coerceToUnsignedInt(try require(key), as: UInt32.self, codingPath: path(key)) }
    func decode(_ type: UInt64.Type, forKey key: Key) throws -> UInt64 { try coerceToUnsignedInt(try require(key), as: UInt64.self, codingPath: path(key)) }

    func decode(_ type: Float.Type,  forKey key: Key) throws -> Float  { Float(try coerceToDouble(try require(key), codingPath: path(key))) }
    func decode(_ type: Double.Type, forKey key: Key) throws -> Double { try coerceToDouble(try require(key), codingPath: path(key)) }

    func decode(_ type: String.Type, forKey key: Key) throws -> String {
        guard case .string(let s) = try require(key) else {
            throw DecodingError.typeMismatch(String.self, DecodingError.Context(
                codingPath: path(key), debugDescription: "Expected String"
            ))
        }
        return s
    }

    func decode<T: Decodable>(_ type: T.Type, forKey key: Key) throws -> T {
        let val = try require(key)
        return try decodeTyped(val, as: type, codingPath: path(key), userInfo: userInfo)
    }

    func nestedContainer<NK: CodingKey>(keyedBy type: NK.Type, forKey key: Key) throws -> KeyedDecodingContainer<NK> {
        let d = try recordFields(try require(key), codingPath: path(key))
        return KeyedDecodingContainer(_SnowedKeyedDecodingContainer<NK>(dict: d, codingPath: path(key), userInfo: userInfo))
    }

    func nestedUnkeyedContainer(forKey key: Key) throws -> UnkeyedDecodingContainer {
        guard case .array(let elems) = try require(key) else {
            throw DecodingError.typeMismatch([Any].self, DecodingError.Context(
                codingPath: path(key), debugDescription: "Expected array"
            ))
        }
        return _SnowedUnkeyedDecodingContainer(elements: elems, codingPath: path(key), userInfo: userInfo)
    }

    func superDecoder() throws -> Decoder {
        let val = dict["super"] ?? .null
        return _SnowedDecoder(value: val, codingPath: codingPath + [_SnowedKey(stringValue: "super")], userInfo: userInfo)
    }

    func superDecoder(forKey key: Key) throws -> Decoder {
        let val = dict[key.stringValue] ?? .null
        return _SnowedDecoder(value: val, codingPath: path(key), userInfo: userInfo)
    }
}

// MARK: - Unkeyed decoding container

private final class _SnowedUnkeyedDecodingContainer: UnkeyedDecodingContainer {
    let elements: [SnowedValue]
    var codingPath: [CodingKey]
    let userInfo: [CodingUserInfoKey: Any]
    var currentIndex: Int = 0
    var count: Int?        { elements.count }
    var isAtEnd: Bool      { currentIndex >= elements.count }

    init(elements: [SnowedValue], codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) {
        self.elements = elements
        self.codingPath = codingPath
        self.userInfo = userInfo
    }

    private func nextValue() throws -> SnowedValue {
        guard !isAtEnd else {
            throw DecodingError.valueNotFound(SnowedValue.self, DecodingError.Context(
                codingPath: codingPath + [_SnowedKey(intValue: currentIndex)],
                debugDescription: "Unkeyed container is at end"
            ))
        }
        defer { currentIndex += 1 }
        return elements[currentIndex]
    }

    private func currentPath() -> [CodingKey] { codingPath + [_SnowedKey(intValue: currentIndex)] }

    func decodeNil() throws -> Bool {
        guard !isAtEnd, case .null = elements[currentIndex] else { return false }
        currentIndex += 1
        return true
    }

    func decode(_ t: Bool.Type)   throws -> Bool   {
        guard case .bool(let b) = try nextValue() else {
            throw DecodingError.typeMismatch(Bool.self, DecodingError.Context(codingPath: currentPath(), debugDescription: "Expected Bool"))
        }
        return b
    }
    func decode(_ t: Int.Type)    throws -> Int    { try coerceToSignedInt(try nextValue(), as: Int.self,    codingPath: currentPath()) }
    func decode(_ t: Int8.Type)   throws -> Int8   { try coerceToSignedInt(try nextValue(), as: Int8.self,   codingPath: currentPath()) }
    func decode(_ t: Int16.Type)  throws -> Int16  { try coerceToSignedInt(try nextValue(), as: Int16.self,  codingPath: currentPath()) }
    func decode(_ t: Int32.Type)  throws -> Int32  { try coerceToSignedInt(try nextValue(), as: Int32.self,  codingPath: currentPath()) }
    func decode(_ t: Int64.Type)  throws -> Int64  { try coerceToSignedInt(try nextValue(), as: Int64.self,  codingPath: currentPath()) }
    func decode(_ t: UInt.Type)   throws -> UInt   { try coerceToUnsignedInt(try nextValue(), as: UInt.self,   codingPath: currentPath()) }
    func decode(_ t: UInt8.Type)  throws -> UInt8  { try coerceToUnsignedInt(try nextValue(), as: UInt8.self,  codingPath: currentPath()) }
    func decode(_ t: UInt16.Type) throws -> UInt16 { try coerceToUnsignedInt(try nextValue(), as: UInt16.self, codingPath: currentPath()) }
    func decode(_ t: UInt32.Type) throws -> UInt32 { try coerceToUnsignedInt(try nextValue(), as: UInt32.self, codingPath: currentPath()) }
    func decode(_ t: UInt64.Type) throws -> UInt64 { try coerceToUnsignedInt(try nextValue(), as: UInt64.self, codingPath: currentPath()) }
    func decode(_ t: Float.Type)  throws -> Float  { Float(try coerceToDouble(try nextValue(), codingPath: currentPath())) }
    func decode(_ t: Double.Type) throws -> Double { try coerceToDouble(try nextValue(), codingPath: currentPath()) }
    func decode(_ t: String.Type) throws -> String {
        guard case .string(let s) = try nextValue() else {
            throw DecodingError.typeMismatch(String.self, DecodingError.Context(codingPath: currentPath(), debugDescription: "Expected String"))
        }
        return s
    }
    func decode<T: Decodable>(_ type: T.Type) throws -> T {
        let val = try nextValue()
        return try decodeTyped(val, as: type, codingPath: currentPath(), userInfo: userInfo)
    }

    func nestedContainer<NK: CodingKey>(keyedBy type: NK.Type) throws -> KeyedDecodingContainer<NK> {
        let d = try recordFields(try nextValue(), codingPath: currentPath())
        return KeyedDecodingContainer(_SnowedKeyedDecodingContainer<NK>(dict: d, codingPath: currentPath(), userInfo: userInfo))
    }

    func nestedUnkeyedContainer() throws -> UnkeyedDecodingContainer {
        guard case .array(let elems) = try nextValue() else {
            throw DecodingError.typeMismatch([Any].self, DecodingError.Context(codingPath: currentPath(), debugDescription: "Expected array"))
        }
        return _SnowedUnkeyedDecodingContainer(elements: elems, codingPath: currentPath(), userInfo: userInfo)
    }

    func superDecoder() throws -> Decoder {
        _SnowedDecoder(value: try nextValue(), codingPath: currentPath(), userInfo: userInfo)
    }
}

// MARK: - Single-value decoding container

private struct _SnowedSingleValueDecodingContainer: SingleValueDecodingContainer {
    let value: SnowedValue
    var codingPath: [CodingKey]
    let userInfo: [CodingUserInfoKey: Any]

    func decodeNil() -> Bool { value == .null }

    func decode(_ t: Bool.Type)   throws -> Bool {
        guard case .bool(let b) = value else {
            throw DecodingError.typeMismatch(Bool.self, DecodingError.Context(codingPath: codingPath, debugDescription: "Expected Bool"))
        }
        return b
    }
    func decode(_ t: Int.Type)    throws -> Int    { try coerceToSignedInt(value,   as: Int.self,    codingPath: codingPath) }
    func decode(_ t: Int8.Type)   throws -> Int8   { try coerceToSignedInt(value,   as: Int8.self,   codingPath: codingPath) }
    func decode(_ t: Int16.Type)  throws -> Int16  { try coerceToSignedInt(value,   as: Int16.self,  codingPath: codingPath) }
    func decode(_ t: Int32.Type)  throws -> Int32  { try coerceToSignedInt(value,   as: Int32.self,  codingPath: codingPath) }
    func decode(_ t: Int64.Type)  throws -> Int64  { try coerceToSignedInt(value,   as: Int64.self,  codingPath: codingPath) }
    func decode(_ t: UInt.Type)   throws -> UInt   { try coerceToUnsignedInt(value, as: UInt.self,   codingPath: codingPath) }
    func decode(_ t: UInt8.Type)  throws -> UInt8  { try coerceToUnsignedInt(value, as: UInt8.self,  codingPath: codingPath) }
    func decode(_ t: UInt16.Type) throws -> UInt16 { try coerceToUnsignedInt(value, as: UInt16.self, codingPath: codingPath) }
    func decode(_ t: UInt32.Type) throws -> UInt32 { try coerceToUnsignedInt(value, as: UInt32.self, codingPath: codingPath) }
    func decode(_ t: UInt64.Type) throws -> UInt64 { try coerceToUnsignedInt(value, as: UInt64.self, codingPath: codingPath) }
    func decode(_ t: Float.Type)  throws -> Float  { Float(try coerceToDouble(value, codingPath: codingPath)) }
    func decode(_ t: Double.Type) throws -> Double { try coerceToDouble(value, codingPath: codingPath) }
    func decode(_ t: String.Type) throws -> String {
        guard case .string(let s) = value else {
            throw DecodingError.typeMismatch(String.self, DecodingError.Context(codingPath: codingPath, debugDescription: "Expected String"))
        }
        return s
    }
    func decode<T: Decodable>(_ type: T.Type) throws -> T {
        try decodeTyped(value, as: type, codingPath: codingPath, userInfo: userInfo)
    }
}

// MARK: - Typed decode helper (handles Date, Data, Decimal interception)

private func decodeTyped<T: Decodable>(
    _ value: SnowedValue,
    as type: T.Type,
    codingPath: [CodingKey],
    userInfo: [CodingUserInfoKey: Any]
) throws -> T {
    if type == Date.self {
        guard case .dateTime(let d) = value else {
            throw DecodingError.typeMismatch(Date.self, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Expected DateTime (0x09)"
            ))
        }
        return d as! T
    }
    if type == Data.self {
        guard case .binary(let d) = value else {
            throw DecodingError.typeMismatch(Data.self, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Expected Binary (0x90 or 0x10)"
            ))
        }
        return d as! T
    }
    if type == Decimal.self || type == SnowedDecimal.self {
        guard case .decimal(let d) = value else {
            throw DecodingError.typeMismatch(T.self, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Expected Decimal (0x92 or 0x12)"
            ))
        }
        if type == SnowedDecimal.self { return d as! T }
        guard let exact = d.decimalValue else {
            throw DecodingError.dataCorrupted(DecodingError.Context(
                codingPath: codingPath,
                debugDescription: "Decimal \(d.value.prefix(60)) can't be represented exactly by Foundation's "
                    + "Decimal (38 significant digits); decode it as SnowedDecimal"
            ))
        }
        return exact as! T
    }
    if type == UUID.self {
        guard case .uuid(let u) = value else {
            throw DecodingError.typeMismatch(UUID.self, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Expected UUID (0x93 or 0x13)"
            ))
        }
        return u as! T
    }
    if let D = T.self as? _SnowedDecodableDictionary.Type {
        return try D._snowedDecode(value, codingPath: codingPath, userInfo: userInfo) as! T
    }
    let dec = _SnowedDecoder(value: value, codingPath: codingPath, userInfo: userInfo)
    return try T(from: dec)
}

// MARK: - Dictionaries (maps, §5.11.1)

/// Dictionaries are read from a Key-Value Array, or from an Object whose keys become String key
/// values, rather than through `Dictionary`'s own `Decodable` conformance.
protocol _SnowedDecodableDictionary {
    static func _snowedDecode(_ value: SnowedValue, codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> Self
}

extension Dictionary: _SnowedDecodableDictionary where Key: Decodable, Value: Decodable {
    static func _snowedDecode(_ value: SnowedValue, codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> Self {
        let pairs: [SnowedKeyValuePair]
        switch value {
        case .keyValueArray(let p): pairs = p
        case .object(let o):        pairs = o.map { SnowedKeyValuePair(key: .string($0.key), value: $0.value) }
        default:
            throw DecodingError.typeMismatch(Self.self, DecodingError.Context(
                codingPath: codingPath, debugDescription: "Expected Key-Value Array (0x41) or Object"
            ))
        }
        var result: [Key: Value] = [:]
        result.reserveCapacity(pairs.count)
        for (i, pair) in pairs.enumerated() {
            let at = codingPath + [_SnowedKey(intValue: i)]
            let key = try decodeTyped(pair.key, as: Key.self, codingPath: at + [_SnowedKey(stringValue: "k")], userInfo: userInfo)
            let val = try decodeTyped(pair.value, as: Value.self, codingPath: at + [_SnowedKey(stringValue: "v")], userInfo: userInfo)
            guard result.updateValue(val, forKey: key) == nil else {
                throw DecodingError.dataCorrupted(DecodingError.Context(
                    codingPath: at,
                    debugDescription: "Two keys are different on the wire but equal as Swift Dictionary keys (§5.11.1)"
                ))
            }
        }
        return result
    }
}
