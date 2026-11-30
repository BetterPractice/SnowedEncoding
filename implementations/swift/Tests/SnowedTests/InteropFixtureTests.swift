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

    @Test func dumpForFixtures() throws {
        guard ProcessInfo.processInfo.environment["SNOWED_DUMP_FIXTURES"] != nil else { return }
        let hex = try SnowedEncoder().encode(song(rating: nil)).map { String(format: "%02X", $0) }.joined(separator: " ")
        print("FIXTURE swift rating=nil \(hex)")
    }

    @Test func encoderStillWritesSwiftFixtures() throws {
        for fx in try loadFixtures() where fx.writer == "swift" {
            let hex = try SnowedEncoder().encode(song(rating: fx.rating))
                .map { String(format: "%02X", $0) }.joined(separator: " ")
            #expect(hex == fx.hex, "\(fx.name): Swift's typed output changed; see tests/interop/README.md")
        }
    }
}
