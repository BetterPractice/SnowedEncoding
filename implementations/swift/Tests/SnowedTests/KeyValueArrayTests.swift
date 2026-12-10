import Testing
import Foundation
@testable import Snowed

private enum Color: String, Codable, Hashable { case red, green }
private struct Point: Codable, Hashable { var x: Int; var y: Int }
private struct Named: Codable, Equatable { var name: String; var enabled: Bool }
private struct Outer: Codable, Equatable { var inner: Named }
private struct Cafe: Codable, Equatable { var café: Int }

private func hex(_ d: Data) -> String { d.map { String(format: "%02X", $0) }.joined(separator: " ") }

@Suite("Key-Value Array (maps, §5.11.1)")
struct KeyValueArrayTests {

    let encoder = headerlessEncoder()
    let decoder = SnowedDecoder()

    private func kv(_ pairs: [(SnowedValue, SnowedValue)]) throws -> Data {
        try encoder.encode(SnowedValue.keyValueArray(pairs.map { SnowedKeyValuePair(key: $0.0, value: $0.1) }))
    }

    // MARK: - Dictionaries are maps

    @Test func intKeysKeepTheirType() throws {
        #expect(hex(try encoder.encode([1: true])) == "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 03 00 FF")
        let m = [1: "a", -5: "b"]
        #expect(try decoder.decode([Int: String].self, from: try encoder.encode(m)) == m)
    }

    @Test func stringKeyedDictionaryIsAMapToo() throws {
        guard case .keyValueArray = try decoder.decode(from: try encoder.encode(["a": 1])) else {
            Issue.record("expected a Key-Value Array"); return
        }
        #expect(hex(try encoder.encode([String: Int]())) == "41 FF")
    }

    @Test func anyKeyTypeRoundTrips() throws {
        let colors: [Color: Int] = [.red: 1, .green: 2]
        #expect(try decoder.decode([Color: Int].self, from: try encoder.encode(colors)) == colors)
        let uuids = [UUID(uuidString: "550E8400-E29B-41D4-A716-446655440000")!: "u"]
        #expect(try decoder.decode([UUID: String].self, from: try encoder.encode(uuids)) == uuids)
        let points = [Point(x: 1, y: 2): "p", Point(x: 3, y: 4): "q"]
        #expect(try decoder.decode([Point: String].self, from: try encoder.encode(points)) == points)
        let nested = ["outer": [1: [true]]]
        #expect(try decoder.decode([String: [Int: [Bool]]].self, from: try encoder.encode(nested)) == nested)
    }

    @Test func outputIsDeterministic() throws {
        let m = Dictionary(uniqueKeysWithValues: (0 ..< 200).map { ($0, "v\($0)") })
        let first = try encoder.encode(m)
        for _ in 0 ..< 5 { #expect(try encoder.encode(Dictionary(uniqueKeysWithValues: m.shuffled())) == first) }
    }

    // MARK: - Maps read Objects too

    @Test func dictionaryReadsAnObject() throws {
        let obj = try encoder.encode(SnowedValue.object(["red": .int64(1)]))
        #expect(try decoder.decode([String: Int].self, from: obj) == ["red": 1])
        #expect(try decoder.decode([Color: Int].self, from: obj) == [.red: 1])
        #expect(try decoder.decode([Int: Int].self, from: Data([0x80, 0x00])) == [:])
        // "1" is a String, not an Int key.
        let one = try encoder.encode(SnowedValue.object(["1": .int64(1)]))
        #expect(throws: DecodingError.self) { try decoder.decode([Int: Int].self, from: one) }
    }

    // MARK: - Records read String-keyed Key-Value Arrays

    @Test func recordReadsStringKeyedKeyValueArray() throws {
        let bytes = try kv([(.string("name"), .string("a")), (.string("enabled"), .bool(false))])
        #expect(try decoder.decode(Named.self, from: bytes) == Named(name: "a", enabled: false))
        let outer = try encoder.encode(SnowedValue.object(["inner": try decoder.decode(from: bytes)]))
        #expect(try decoder.decode(Outer.self, from: outer) == Outer(inner: Named(name: "a", enabled: false)))
    }

    @Test func recordKeysAreNormalizedAndMustNotCollide() throws {
        #expect(try decoder.decode(Cafe.self, from: try kv([(.string("cafe\u{301}"), .int64(1))])) == Cafe(café: 1))
        #expect(throws: DecodingError.self) {
            try decoder.decode(Cafe.self, from: try kv([(.string("caf\u{E9}"), .int64(1)), (.string("cafe\u{301}"), .int64(2))]))
        }
    }

    @Test func recordRejectsNonStringKeys() {
        #expect(throws: DecodingError.self) { try decoder.decode(Named.self, from: try kv([(.int64(1), .int64(2))])) }
    }

    // MARK: - Duplicates

    @Test func keysEqualInSwiftButDifferentOnTheWireFail() throws {
        // 0.0 and -0.0 are different bit patterns (distinct wire keys) but equal Double keys.
        let bytes = try kv([(.float64(0.0), .int64(1)), (.float64(-0.0), .int64(2))])
        guard case .keyValueArray(let pairs) = try decoder.decode(from: bytes) else { Issue.record("not a map"); return }
        #expect(pairs.count == 2)
        #expect(throws: DecodingError.self) { try decoder.decode([Double: Int].self, from: bytes) }
        // NFC and NFD String keys are distinct values but equal Swift Strings.
        let strings = try kv([(.string("\u{E9}"), .int64(1)), (.string("e\u{301}"), .int64(2))])
        #expect(throws: DecodingError.self) { try decoder.decode([String: Int].self, from: strings) }
    }

    // MARK: - Depth

    @Test func pairObjectsCountTowardDepth() throws {
        // 31 nested [Int: …] maps = 62 containers, plus the innermost [Int] = 63: fits.
        var json: SnowedValue = .array([.int64(1)])
        for _ in 0 ..< 31 { json = .keyValueArray([SnowedKeyValuePair(key: .int64(0), value: json)]) }
        _ = try decoder.decode(from: try encoder.encode(json))
        // One more map is 65.
        let deeper = SnowedValue.keyValueArray([SnowedKeyValuePair(key: .int64(0), value: json)])
        #expect(throws: EncodingError.self) { try encoder.encode(deeper) }
    }
}
