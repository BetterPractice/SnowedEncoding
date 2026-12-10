import Testing
import Foundation
@testable import Snowed

/// Spec §3.3: varuint Binary-family (0x90–0xAF) lengths are minimal unsigned LEB128.
@Suite("Varuint")
struct VaruintTests {

    static let boundaries: [(UInt64, [UInt8])] = [
        (0, [0x00]),
        (5, [0x05]),
        (127, [0x7F]),
        (128, [0x80, 0x01]),
        (300, [0xAC, 0x02]),
        (16_383, [0xFF, 0x7F]),
        (16_384, [0x80, 0x80, 0x01]),
        (UInt64(Int64.max), [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]),
        (1 << 63, [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01]),
        (UInt64.max, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01]),
    ]

    @Test(arguments: boundaries)
    func encodesShortestForm(_ value: UInt64, _ bytes: [UInt8]) {
        #expect(Varuint.encode(value) == bytes)
    }

    @Test(arguments: boundaries)
    func decodesAndAdvances(_ value: UInt64, _ bytes: [UInt8]) throws {
        let input = [0xAA] + bytes + [0xBB]
        var offset = 1
        #expect(try Varuint.read(input, at: &offset) == value)
        #expect(offset == 1 + bytes.count)
    }

    @Test(arguments: [
        [0x80, 0x00],                   // 0, padded
        [0x85, 0x00],                   // 5, padded
        [0x90, 0x00],                   // 16, padded (a padded UUID length)
        [0xFF, 0x80, 0x00],             // 127, padded twice
        [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00],
    ] as [[UInt8]])
    func rejectsNonMinimal(_ bytes: [UInt8]) {
        var offset = 0
        #expect(throws: Varuint.ReadError.nonMinimal) { try Varuint.read(bytes, at: &offset) }
        #expect(offset == 0)
    }

    @Test(arguments: [
        [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02],        // 10th byte > 0x01
        [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F],
        [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x81, 0x00],  // 11 bytes
    ] as [[UInt8]])
    func rejectsOverflow(_ bytes: [UInt8]) {
        var offset = 0
        #expect(throws: Varuint.ReadError.overflow) { try Varuint.read(bytes, at: &offset) }
    }

    @Test(arguments: [
        [],
        [0x80],
        [0xFF, 0xFF],
        [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
    ] as [[UInt8]])
    func rejectsTruncation(_ bytes: [UInt8]) {
        var offset = 0
        #expect(throws: Varuint.ReadError.truncated) { try Varuint.read(bytes, at: &offset) }
    }

    // MARK: Through the decoder

    @Test func stringLengthCrossesOneByte() throws {
        let s = String(repeating: "x", count: 200)
        let encoder = SnowedEncoder()
        encoder.suppressDocumentHeader = true
        let bytes = [UInt8](try encoder.encode(SnowedValue.string(s)))
        #expect(Array(bytes.prefix(3)) == [0x91, 0xC8, 0x01])
        #expect(bytes.count == 3 + 200)
        #expect(try SnowedDecoder().decode(from: Data(bytes)) == .string(s))
    }

    @Test(arguments: [
        [0x90, 0x80, 0x00],                         // non-minimal length 0
        [0x91, 0x85, 0x00, 0x68, 0x65, 0x6C, 0x6C, 0x6F],
        [0x93, 0x90, 0x00] + [UInt8](repeating: 0, count: 16),  // padded UUID length
        [0x93, 0x0F] + [UInt8](repeating: 0, count: 15),        // UUID length ≠ 16
        [0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02],  // overflow
        [0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01],  // 2^64-1 > Int.max
        [0x90, 0x80],                               // truncated length
        [0x95, 0x80],                               // unknown Binary subtype, truncated length
        [0x90, 0x05, 0x01, 0x02],                   // length past end of input
        [0xFE, 0x80, 0x00, 0x00],                   // header revision 0, padded
        [0xFE, 0x80],                               // header revision truncated
        [0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02, 0x00],  // revision overflows
    ] as [[UInt8]])
    func decoderRejects(_ bytes: [UInt8]) {
        #expect(throws: DecodingError.self) { try SnowedDecoder().decode(from: Data(bytes)) }
    }
}
