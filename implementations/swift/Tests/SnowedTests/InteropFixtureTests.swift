import Testing
import Foundation
@testable import Snowed

/// Swift model of the record in `tests/interop/song.json`; mirrors the Kotlin `Song` in InteropFixtureTest.kt.
private struct Song: Codable, Equatable {
    enum Kind: String, Codable { case original, cover }
    var id: UUID
    var title: String
    var plays: UInt32
    var bpm: Double
    var artwork: Data
    var addedAt: Date
    var price: Decimal
    var tags: [String]
    var rating: Int8?
    var enabled: Bool = true
    var kind: Kind
    var playsByYear: [Int: UInt32]
    var ratings: [String: Int]
}

private struct Fixture: Decodable {
    let name: String
    let writer: String
    let target: String
    let rating: Int8?
    let hex: String
    var bytes: Data { Data(hex.split(separator: " ").map { UInt8($0, radix: 16)! }) }
}

private struct FixtureFile: Decodable { let fixtures: [Fixture] }

private func loadFixtures() throws -> [Fixture] {
    // #filePath is .../implementations/swift/Tests/SnowedTests/InteropFixtureTests.swift
    var url = URL(fileURLWithPath: #filePath)
    for _ in 0 ..< 5 { url.deleteLastPathComponent() }
    let data = try Data(contentsOf: url.appendingPathComponent("tests/interop/song.json"))
    return try JSONDecoder().decode(FixtureFile.self, from: data).fixtures
}

private func song(rating: Int8?) -> Song {
    Song(id: UUID(uuidString: "550E8400-E29B-41D4-A716-446655440000")!, title: "Blue Monk", plays: 4_000_000_000,
         bpm: 92.5, artwork: Data([0xDE, 0xAD, 0xBE, 0xEF]), addedAt: Date(timeIntervalSince1970: 1_700_000_000.5),
         price: Decimal(string: "1.25")!, tags: ["jazz", "piano"], rating: rating, kind: .cover,
         playsByYear: [2023: 10, 2024: 20], ratings: ["alice": 5, "bob": 4])
}

/// Typed fixtures shared with Kotlin (see `tests/interop/README.md`).
@Suite("Interop Fixtures")
struct InteropFixtureTests {

    @Test func decodesEveryFixture() throws {
        let fixtures = try loadFixtures()
        #expect(!fixtures.isEmpty)
        for fx in fixtures {
            let decoded = try SnowedDecoder().decode(Song.self, from: fx.bytes)
            #expect(decoded == song(rating: fx.rating), "\(fx.name)")
        }
    }

    @Test func everyFixtureNamesAKnownTarget() throws {
        for fx in try loadFixtures() {
            #expect(SnowedEncoder.Target(rawValue: fx.target) != nil, "\(fx.name): target \(fx.target)")
        }
    }

    @Test func dumpForFixtures() throws {
        guard ProcessInfo.processInfo.environment["SNOWED_DUMP_FIXTURES"] != nil else { return }
        for target in SnowedEncoder.Target.allCases {
            print("FIXTURE swift target=\(target.rawValue) rating=nil \(try hex(song(rating: nil), target: target))")
        }
    }

    /// Each fixture's target with every other option at its default, so 0.4 output starts with `FE 01`.
    @Test func encoderStillWritesSwiftFixtures() throws {
        let swift = try loadFixtures().filter { $0.writer == "swift" }
        #expect(Set(swift.map(\.target)) == ["0.4", "0.3"])
        for fx in swift {
            let target = try #require(SnowedEncoder.Target(rawValue: fx.target))
            #expect(try hex(song(rating: fx.rating), target: target) == fx.hex,
                    "\(fx.name): Swift's typed output changed; see tests/interop/README.md")
        }
    }
}

private func hex(_ value: Song, target: SnowedEncoder.Target) throws -> String {
    let encoder = SnowedEncoder()
    encoder.target = target
    return try encoder.encode(value).map { String(format: "%02X", $0) }.joined(separator: " ")
}
