import Foundation

// MARK: - Public API

/// Encodes `Codable` values into Snowed binary format.
///
/// Usage mirrors `JSONEncoder`:
/// ```swift
/// let encoder = SnowedEncoder()
/// let data = try encoder.encode(myValue)
/// ```
///
/// `Date`, `Data`, `Decimal` and `UUID` values are intercepted and encoded as
/// their native Snowed types (DateTime 0x09, Binary 0x10, Decimal 0x12,
/// UUID 0x13) regardless of how the type's own `Encodable` conformance would
/// otherwise encode them, at the root as well as inside containers.
public final class SnowedEncoder {

    /// Contextual user info passed to encoding containers.
    public var userInfo: [CodingUserInfoKey: Any] = [:]

    /// The maximum nesting depth of Arrays and Objects (spec §7.2). The root
    /// container counts as depth 1; scalars don't count. Exceeding it is an
    /// encode error, so the encoder never writes a document that a decoder
    /// with the same limit rejects. Defaults to 64.
    public var maxDepth: Int = 64

    public init() {}

    /// Encodes a `Codable` value into Snowed binary data.
    public func encode<T: Encodable>(_ value: T) throws -> Data {
        let state = _SnowedEncodingState(maxDepth: maxDepth)
        var info = userInfo
        info[_SnowedEncodingState.key] = state
        let tree = try encodeToSnowedValue(value, codingPath: [], userInfo: info)
        if let error = state.error { throw error }
        return Data(try serializeValue(tree, maxDepth: maxDepth))
    }

    /// Encodes a ``SnowedValue`` directly into Snowed binary data,
    /// bypassing the `Codable` system.
    public func encode(_ value: SnowedValue) throws -> Data {
        Data(try serializeValue(value, maxDepth: maxDepth))
    }
}

/// Encodes one value to a ``SnowedValue`` tree through the `Codable` machinery.
func encodeToSnowedValue<T: Encodable>(_ value: T, codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> SnowedValue {
    if let native = try nativeSnowedValue(value, codingPath: codingPath, userInfo: userInfo) { return native }
    let enc = _SnowedEncoder(codingPath: codingPath, userInfo: userInfo)
    try value.encode(to: enc)
    return enc.storage
}

/// The native Snowed value for types whose own `Encodable` conformance would write something
/// else: Foundation types (e.g. `Date` as seconds since 2001), and dictionaries, which are maps
/// (Key-Value Arrays, §5.11.1) rather than `Dictionary`'s keyed or `[k, v, k, v]` forms.
private func nativeSnowedValue<T: Encodable>(_ value: T, codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> SnowedValue? {
    if let dict = value as? _SnowedEncodableDictionary {
        return try dict._snowedEncode(codingPath: codingPath, userInfo: userInfo)
    }
    switch value {
    case let v as Data:          return .binary(v)
    case let v as Date:          return .dateTime(v)
    case let v as SnowedDecimal: return .decimal(v)
    case let v as Decimal:
        guard let d = SnowedDecimal(v) else {
            throw EncodingError.invalidValue(v, EncodingError.Context(
                codingPath: codingPath,
                debugDescription: "NaN has no Snowed Decimal representation (§5.9)"
            ))
        }
        return .decimal(d)
    case let v as UUID:          return .uuid(v)
    default:                     return nil
    }
}

/// Dictionaries are written as Key-Value Arrays (§5.11.1), whatever the key type.
protocol _SnowedEncodableDictionary {
    func _snowedEncode(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> SnowedValue
}

extension Dictionary: _SnowedEncodableDictionary where Key: Encodable, Value: Encodable {
    func _snowedEncode(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) throws -> SnowedValue {
        // The Key-Value Array and each pair Object are containers (§7.2).
        _SnowedEncodingState.enterContainer(userInfo, codingPath)
        try _SnowedEncodingState.check(userInfo)
        var pairs: [(identity: [UInt8], pair: SnowedKeyValuePair)] = []
        pairs.reserveCapacity(count)
        for (i, (k, v)) in enumerated() {
            let at = codingPath + [_SnowedKey(intValue: i)]
            _SnowedEncodingState.enterContainer(userInfo, at)
            try _SnowedEncodingState.check(userInfo)
            let key = try encodeToSnowedValue(k, codingPath: at + [_SnowedKey(stringValue: "k")], userInfo: userInfo)
            let val = try encodeToSnowedValue(v, codingPath: at + [_SnowedKey(stringValue: "v")], userInfo: userInfo)
            pairs.append((try keyIdentity(key), SnowedKeyValuePair(key: key, value: val)))
        }
        // Dictionary order varies between runs; sort by the encoded key for stable output.
        pairs.sort { $0.identity.lexicographicallyPrecedes($1.identity) }
        return .keyValueArray(pairs.map(\.pair))
    }
}

/// Errors found where the encoding containers can't throw (they commit in `deinit`). Carried
/// in `userInfo`, which every container already passes down, and thrown once encoding ends.
final class _SnowedEncodingState {
    static let key = CodingUserInfoKey(rawValue: "io.snowed.encodingState")!
    let maxDepth: Int
    private(set) var error: EncodingError?

    init(maxDepth: Int) { self.maxDepth = maxDepth }

    func record(_ error: EncodingError) {
        if self.error == nil { self.error = error }
    }

    static func of(_ userInfo: [CodingUserInfoKey: Any]) -> _SnowedEncodingState? {
        userInfo[key] as? _SnowedEncodingState
    }

    /// Called when a container is created. `codingPath.count` is the number of containers
    /// around it, so the new one is at depth `codingPath.count + 1` (§7.2). Containers can't
    /// throw, so the error is recorded and thrown by the next value encode, which stops a
    /// recursive model before it can overflow the stack.
    static func enterContainer(_ userInfo: [CodingUserInfoKey: Any], _ codingPath: [CodingKey]) {
        guard let state = of(userInfo), codingPath.count >= state.maxDepth else { return }
        state.record(EncodingError.invalidValue(codingPath.count + 1, EncodingError.Context(
            codingPath: codingPath, debugDescription: "Maximum nesting depth (\(state.maxDepth)) exceeded"
        )))
    }

    /// Throws a recorded error before encoding another value.
    static func check(_ userInfo: [CodingUserInfoKey: Any]) throws {
        if let error = of(userInfo)?.error { throw error }
    }
}

// MARK: - Serialization

private func serializeValue(_ value: SnowedValue, maxDepth: Int) throws -> [UInt8] {
    var out: [UInt8] = []
    try appendValue(value, to: &out, codingPath: [], depth: 0, maxDepth: maxDepth)
    return out
}

private func depthExceeded(_ value: SnowedValue, _ maxDepth: Int, _ codingPath: [CodingKey]) -> EncodingError {
    EncodingError.invalidValue(value, EncodingError.Context(
        codingPath: codingPath,
        debugDescription: "Maximum nesting depth (\(maxDepth)) exceeded"
    ))
}

private func appendValue(
    _ value: SnowedValue, to out: inout [UInt8], codingPath: [CodingKey], depth: Int, maxDepth: Int
) throws {
    switch value {
    case .null:
        out.append(0x00)

    case .bool(let b):
        out.append(b ? 0x03 : 0x02)

    case .int64(let i):
        out.append(0x04)
        appendLE64(UInt64(bitPattern: i), to: &out)

    case .uint64(let u):
        out.append(0x05)
        appendLE64(u, to: &out)

    case .float64(let f):
        out.append(0x08)
        appendLE64(f.bitPattern, to: &out)

    case .dateTime(let d):
        out.append(0x09)
        appendLE64((d.timeIntervalSince1970 * 1000.0).bitPattern, to: &out)

    case .binary(let data):
        out.append(0x10)
        Varuint.append(UInt64(data.count), to: &out)
        out.append(contentsOf: data)

    case .string(let s):
        let utf8 = Array(s.utf8)
        out.append(0x11)
        Varuint.append(UInt64(utf8.count), to: &out)
        out.append(contentsOf: utf8)

    case .decimal(let d):
        let utf8 = Array(d.value.utf8)
        out.append(0x12)
        Varuint.append(UInt64(utf8.count), to: &out)
        out.append(contentsOf: utf8)

    case .uuid(let u):
        out.append(0x13)
        Varuint.append(16, to: &out)
        withUnsafeBytes(of: u.uuid) { out.append(contentsOf: $0) }

    case .array(let elements):
        guard depth < maxDepth else { throw depthExceeded(value, maxDepth, codingPath) }
        out.append(0x40)
        for element in elements {
            try appendValue(element, to: &out, codingPath: codingPath, depth: depth + 1, maxDepth: maxDepth)
        }
        out.append(0xFF)

    case .keyValueArray(let pairs):
        // The Key-Value Array and each pair Object count toward the depth (§7.2).
        guard depth + 1 < maxDepth || (depth < maxDepth && pairs.isEmpty) else {
            throw depthExceeded(value, maxDepth, codingPath)
        }
        out.append(0x41)
        for pair in pairs {
            out.append(0x80)
            out.append(contentsOf: [0x01, UInt8(ascii: "k")])
            try appendValue(pair.key, to: &out, codingPath: codingPath, depth: depth + 2, maxDepth: maxDepth)
            out.append(contentsOf: [0x01, UInt8(ascii: "v")])
            try appendValue(pair.value, to: &out, codingPath: codingPath, depth: depth + 2, maxDepth: maxDepth)
            out.append(0x00)
        }
        out.append(0xFF)

    case .object(let dict):
        guard depth < maxDepth else { throw depthExceeded(value, maxDepth, codingPath) }
        out.append(0x80)
        for key in dict.keys.sorted() {         // sorted for deterministic output
            // Written in NFC (§6.1). A Swift dictionary can't hold two keys that differ
            // only in normalization (String equality is canonical), so no collision here.
            let keyUTF8 = Array(normalizedKey(key).utf8)
            guard !keyUTF8.isEmpty else {
                // A 0x00 length byte is the object terminator (spec §6).
                throw EncodingError.invalidValue(
                    key,
                    EncodingError.Context(
                        codingPath: codingPath,
                        debugDescription: "Object key must not be empty"
                    )
                )
            }
            guard keyUTF8.count <= 255 else {
                throw EncodingError.invalidValue(
                    key,
                    EncodingError.Context(
                        codingPath: codingPath,
                        debugDescription: "Object key '\(key)' exceeds 255 UTF-8 bytes"
                    )
                )
            }
            out.append(UInt8(keyUTF8.count))
            out.append(contentsOf: keyUTF8)
            try appendValue(dict[key]!, to: &out, codingPath: codingPath, depth: depth + 1, maxDepth: maxDepth)
        }
        out.append(0x00)                        // zero-length key terminator
    }
}

@inline(__always)
private func appendLE64(_ value: UInt64, to out: inout [UInt8]) {
    withUnsafeBytes(of: value.littleEndian) { out.append(contentsOf: $0) }
}

// MARK: - Internal encoder

final class _SnowedEncoder: Encoder {
    var codingPath: [CodingKey]
    var userInfo: [CodingUserInfoKey: Any]
    var storage: SnowedValue = .null

    init(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any]) {
        self.codingPath = codingPath
        self.userInfo = userInfo
    }

    func container<Key: CodingKey>(keyedBy type: Key.Type) -> KeyedEncodingContainer<Key> {
        // Several keyed containers from one encoder share one object, as with JSONEncoder:
        // e.g. a subclass calling `super.encode(to: encoder)` then adding its own keys.
        let container = _SnowedKeyedEncodingContainer<Key>(
            codingPath: codingPath,
            userInfo: userInfo,
            commit: { [weak self] in self?.mergeObject($0) }
        )
        return KeyedEncodingContainer(container)
    }

    /// Adds a keyed container's entries to the object already stored (later keys win).
    private func mergeObject(_ value: SnowedValue) {
        guard case .object(let new) = value, case .object(var existing) = storage else {
            storage = value
            return
        }
        for (k, v) in new { existing[k] = v }
        storage = .object(existing)
    }

    func unkeyedContainer() -> UnkeyedEncodingContainer {
        _SnowedUnkeyedEncodingContainer(
            codingPath: codingPath,
            userInfo: userInfo,
            commit: { [weak self] in self?.storage = $0 }
        )
    }

    func singleValueContainer() -> SingleValueEncodingContainer {
        _SnowedSingleValueEncodingContainer(
            codingPath: codingPath,
            userInfo: userInfo,
            commit: { [weak self] in self?.storage = $0 }
        )
    }
}

// MARK: - Keyed encoding container

private final class _SnowedKeyedEncodingContainer<Key: CodingKey>: KeyedEncodingContainerProtocol {
    var codingPath: [CodingKey]
    private let userInfo: [CodingUserInfoKey: Any]
    private let commit: (SnowedValue) -> Void
    private var pairs: [(String, SnowedValue)] = []
    private var pendingEncoders: [(String, _SnowedEncoder)] = []

    init(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any], commit: @escaping (SnowedValue) -> Void) {
        self.codingPath = codingPath
        self.userInfo = userInfo
        self.commit = commit
        _SnowedEncodingState.enterContainer(userInfo, codingPath)
    }

    deinit {
        for (k, enc) in pendingEncoders { set(enc.storage, keyStr: k) }
        var dict: [String: SnowedValue] = [:]
        for (k, v) in pairs { dict[k] = v }
        commit(.object(dict))
    }

    private func set(_ value: SnowedValue, keyStr: String) {
        // `==` on String is canonical equivalence, so this also finds a key that differs only
        // in Unicode normalization. That's a collision (§6.1), not a re-encode of the same key.
        if let idx = pairs.lastIndex(where: { $0.0 == keyStr }) {
            if !pairs[idx].0.utf8.elementsEqual(keyStr.utf8) {
                (userInfo[_SnowedEncodingState.key] as? _SnowedEncodingState)?.record(
                    EncodingError.invalidValue(keyStr, EncodingError.Context(
                        codingPath: codingPath,
                        debugDescription: "Two keys are both \"\(normalizedKey(keyStr))\" after NFC normalization (§6.1)"
                    ))
                )
            }
            pairs[idx].1 = value
        } else {
            pairs.append((keyStr, value))
        }
    }

    private func set(_ value: SnowedValue, key: Key) { set(value, keyStr: key.stringValue) }

    func encodeNil(forKey key: Key)             throws { set(.null,          key: key) }
    func encode(_ v: Bool,   forKey key: Key)   throws { set(.bool(v),       key: key) }
    func encode(_ v: Int,    forKey key: Key)   throws { set(.int64(Int64(v)), key: key) }
    func encode(_ v: Int8,   forKey key: Key)   throws { set(.int64(Int64(v)), key: key) }
    func encode(_ v: Int16,  forKey key: Key)   throws { set(.int64(Int64(v)), key: key) }
    func encode(_ v: Int32,  forKey key: Key)   throws { set(.int64(Int64(v)), key: key) }
    func encode(_ v: Int64,  forKey key: Key)   throws { set(.int64(v),      key: key) }
    func encode(_ v: UInt,   forKey key: Key)   throws { set(.uint64(UInt64(v)), key: key) }
    func encode(_ v: UInt8,  forKey key: Key)   throws { set(.uint64(UInt64(v)), key: key) }
    func encode(_ v: UInt16, forKey key: Key)   throws { set(.uint64(UInt64(v)), key: key) }
    func encode(_ v: UInt32, forKey key: Key)   throws { set(.uint64(UInt64(v)), key: key) }
    func encode(_ v: UInt64, forKey key: Key)   throws { set(.uint64(v),     key: key) }
    func encode(_ v: Float,  forKey key: Key)   throws { set(.float64(Double(v)), key: key) }
    func encode(_ v: Double, forKey key: Key)   throws { set(.float64(v),    key: key) }
    func encode(_ v: String, forKey key: Key)   throws { set(.string(v),     key: key) }

    func encode<T: Encodable>(_ value: T, forKey key: Key) throws {
        if let native = try nativeSnowedValue(value, codingPath: codingPath, userInfo: userInfo) { set(native, key: key); return }
        let sub = _SnowedEncoder(codingPath: codingPath + [key], userInfo: userInfo)
        try _SnowedEncodingState.check(userInfo)
        try value.encode(to: sub)
        set(sub.storage, keyStr: key.stringValue)
    }

    func nestedContainer<NK: CodingKey>(keyedBy type: NK.Type, forKey key: Key) -> KeyedEncodingContainer<NK> {
        let keyStr = key.stringValue
        let container = _SnowedKeyedEncodingContainer<NK>(
            codingPath: codingPath + [key],
            userInfo: userInfo,
            commit: { [weak self] in self?.set($0, keyStr: keyStr) }
        )
        return KeyedEncodingContainer(container)
    }

    func nestedUnkeyedContainer(forKey key: Key) -> UnkeyedEncodingContainer {
        let keyStr = key.stringValue
        return _SnowedUnkeyedEncodingContainer(
            codingPath: codingPath + [key],
            userInfo: userInfo,
            commit: { [weak self] in self?.set($0, keyStr: keyStr) }
        )
    }

    func superEncoder() -> Encoder                  { makeSuperEncoder(keyStr: "super") }
    func superEncoder(forKey key: Key) -> Encoder   { makeSuperEncoder(keyStr: key.stringValue) }

    private func makeSuperEncoder(keyStr: String) -> Encoder {
        let enc = _SnowedEncoder(codingPath: codingPath + [_SnowedKey(stringValue: keyStr)], userInfo: userInfo)
        pendingEncoders.append((keyStr, enc))
        return enc
    }
}

// MARK: - Unkeyed encoding container

private final class _SnowedUnkeyedEncodingContainer: UnkeyedEncodingContainer {
    var codingPath: [CodingKey]
    private let userInfo: [CodingUserInfoKey: Any]
    private let commit: (SnowedValue) -> Void
    private var elements: [SnowedValue] = []
    private var pendingSuperEncoders: [(Int, _SnowedEncoder)] = []
    var count: Int { elements.count }

    init(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any], commit: @escaping (SnowedValue) -> Void) {
        self.codingPath = codingPath
        self.userInfo = userInfo
        self.commit = commit
        _SnowedEncodingState.enterContainer(userInfo, codingPath)
    }

    deinit {
        for (idx, enc) in pendingSuperEncoders { elements[idx] = enc.storage }
        commit(.array(elements))
    }

    private func push(_ value: SnowedValue) { elements.append(value) }

    func encodeNil()             throws { push(.null) }
    func encode(_ v: Bool)       throws { push(.bool(v)) }
    func encode(_ v: Int)        throws { push(.int64(Int64(v))) }
    func encode(_ v: Int8)       throws { push(.int64(Int64(v))) }
    func encode(_ v: Int16)      throws { push(.int64(Int64(v))) }
    func encode(_ v: Int32)      throws { push(.int64(Int64(v))) }
    func encode(_ v: Int64)      throws { push(.int64(v)) }
    func encode(_ v: UInt)       throws { push(.uint64(UInt64(v))) }
    func encode(_ v: UInt8)      throws { push(.uint64(UInt64(v))) }
    func encode(_ v: UInt16)     throws { push(.uint64(UInt64(v))) }
    func encode(_ v: UInt32)     throws { push(.uint64(UInt64(v))) }
    func encode(_ v: UInt64)     throws { push(.uint64(v)) }
    func encode(_ v: Float)      throws { push(.float64(Double(v))) }
    func encode(_ v: Double)     throws { push(.float64(v)) }
    func encode(_ v: String)     throws { push(.string(v)) }

    func encode<T: Encodable>(_ value: T) throws {
        if let native = try nativeSnowedValue(value, codingPath: codingPath, userInfo: userInfo) { push(native); return }
        let idx = elements.count
        elements.append(.null)                      // reserve slot
        let sub = _SnowedEncoder(codingPath: codingPath + [_SnowedKey(intValue: idx)], userInfo: userInfo)
        try _SnowedEncodingState.check(userInfo)
        try value.encode(to: sub)
        elements[idx] = sub.storage
    }

    func nestedContainer<NK: CodingKey>(keyedBy type: NK.Type) -> KeyedEncodingContainer<NK> {
        let idx = elements.count
        elements.append(.null)
        let container = _SnowedKeyedEncodingContainer<NK>(
            codingPath: codingPath + [_SnowedKey(intValue: idx)],
            userInfo: userInfo,
            commit: { [weak self] in self?.elements[idx] = $0 }
        )
        return KeyedEncodingContainer(container)
    }

    func nestedUnkeyedContainer() -> UnkeyedEncodingContainer {
        let idx = elements.count
        elements.append(.null)
        return _SnowedUnkeyedEncodingContainer(
            codingPath: codingPath + [_SnowedKey(intValue: idx)],
            userInfo: userInfo,
            commit: { [weak self] in self?.elements[idx] = $0 }
        )
    }

    func superEncoder() -> Encoder {
        let idx = elements.count
        elements.append(.null)
        let enc = _SnowedEncoder(codingPath: codingPath + [_SnowedKey(intValue: idx)], userInfo: userInfo)
        pendingSuperEncoders.append((idx, enc))
        return enc
    }
}

// MARK: - Single-value encoding container

private final class _SnowedSingleValueEncodingContainer: SingleValueEncodingContainer {
    var codingPath: [CodingKey]
    private let userInfo: [CodingUserInfoKey: Any]
    private let commit: (SnowedValue) -> Void

    init(codingPath: [CodingKey], userInfo: [CodingUserInfoKey: Any], commit: @escaping (SnowedValue) -> Void) {
        self.codingPath = codingPath
        self.userInfo = userInfo
        self.commit = commit
    }

    func encodeNil()         throws { commit(.null) }
    func encode(_ v: Bool)   throws { commit(.bool(v)) }
    func encode(_ v: Int)    throws { commit(.int64(Int64(v))) }
    func encode(_ v: Int8)   throws { commit(.int64(Int64(v))) }
    func encode(_ v: Int16)  throws { commit(.int64(Int64(v))) }
    func encode(_ v: Int32)  throws { commit(.int64(Int64(v))) }
    func encode(_ v: Int64)  throws { commit(.int64(v)) }
    func encode(_ v: UInt)   throws { commit(.uint64(UInt64(v))) }
    func encode(_ v: UInt8)  throws { commit(.uint64(UInt64(v))) }
    func encode(_ v: UInt16) throws { commit(.uint64(UInt64(v))) }
    func encode(_ v: UInt32) throws { commit(.uint64(UInt64(v))) }
    func encode(_ v: UInt64) throws { commit(.uint64(v)) }
    func encode(_ v: Float)  throws { commit(.float64(Double(v))) }
    func encode(_ v: Double) throws { commit(.float64(v)) }
    func encode(_ v: String) throws { commit(.string(v)) }

    func encode<T: Encodable>(_ value: T) throws {
        if let native = try nativeSnowedValue(value, codingPath: codingPath, userInfo: userInfo) { commit(native); return }
        let sub = _SnowedEncoder(codingPath: codingPath, userInfo: userInfo)
        try _SnowedEncodingState.check(userInfo)
        try value.encode(to: sub)
        commit(sub.storage)
    }
}

// MARK: - Coding key helper

internal struct _SnowedKey: CodingKey {
    var stringValue: String
    var intValue: Int?

    init(stringValue: String) { self.stringValue = stringValue }
    init(intValue: Int)       { self.intValue = intValue; self.stringValue = "\(intValue)" }
}
