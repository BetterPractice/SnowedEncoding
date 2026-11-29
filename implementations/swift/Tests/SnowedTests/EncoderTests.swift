import Testing
import Foundation
@testable import Snowed

private final class Node: Codable, Equatable {
    var child: Node?
    init(_ child: Node?) { self.child = child }
    static func == (a: Node, b: Node) -> Bool { a.child == b.child }
}

/// A chain of `containers` nested objects.
private func chain(_ containers: Int) -> Node {
    var node = Node(nil)
    for _ in 1 ..< containers { node = Node(node) }
    return node
}

private func nestedArrays(_ depth: Int) -> SnowedValue {
    var v = SnowedValue.array([.int64(1)])
    for _ in 1 ..< depth { v = .array([v]) }
    return v
}

private func hex(_ d: Data) -> String { d.map { String(format: "%02X", $0) }.joined(separator: " ") }

@Suite("Encoder")
struct EncoderTests {

    let encoder = SnowedEncoder()
    let decoder = SnowedDecoder()

    // MARK: - Root values use the native Snowed types

    @Test func rootDateIsDateTime() throws {
        let bytes = try encoder.encode(Date(timeIntervalSince1970: 1))
        #expect(hex(bytes) == "09 00 00 00 00 00 40 8F 40") // 1000.0 ms
        #expect(try decoder.decode(Date.self, from: bytes) == Date(timeIntervalSince1970: 1))
    }

    @Test func rootDataIsBinary() throws {
        let bytes = try encoder.encode(Data([1, 2]))
        #expect(hex(bytes) == "10 02 00 00 00 00 00 00 00 01 02")
        #expect(try decoder.decode(Data.self, from: bytes) == Data([1, 2]))
    }

    @Test func rootUUIDIsUUID() throws {
        let uuid = UUID(uuidString: "550E8400-E29B-41D4-A716-446655440000")!
        let bytes = try encoder.encode(uuid)
        #expect(hex(bytes) == "13 10 00 00 00 00 00 00 00 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00")
        #expect(try decoder.decode(UUID.self, from: bytes) == uuid)
    }

    @Test func rootDecimalIsDecimal() throws {
        let bytes = try encoder.encode(Decimal(string: "1.5")!)
        #expect(hex(bytes) == "12 03 00 00 00 00 00 00 00 31 2E 35")
        #expect(try decoder.decode(Decimal.self, from: bytes) == Decimal(string: "1.5")!)
    }

    @Test func rootNativeTypesFromKotlinBytes() throws {
        // What Kotlin writes for a root SnowedDateTime(1000.0), and the Float64 Swift used to write.
        let dateTime = Data([0x09, 0, 0, 0, 0, 0, 0x40, 0x8F, 0x40])
        #expect(try decoder.decode(Date.self, from: dateTime) == Date(timeIntervalSince1970: 1))
        let float64 = Data([0x08, 0, 0, 0, 0, 0, 0x40, 0x8F, 0x40])
        #expect(throws: DecodingError.self) { try decoder.decode(Date.self, from: float64) }
    }

    // MARK: - Depth limit (spec §7.2)

    @Test func depth64EncodesAndDecodes() throws {
        #expect(try decoder.decode(Node.self, from: try encoder.encode(chain(64))) == chain(64))
        _ = try decoder.decode(from: try encoder.encode(nestedArrays(64)))
    }

    @Test func depth65FailsToEncode() throws {
        #expect(throws: EncodingError.self) { try encoder.encode(chain(65)) }
        #expect(throws: EncodingError.self) { try encoder.encode(nestedArrays(65)) }
    }

    @Test func deepRecursiveModelFailsWithoutOverflowingTheStack() {
        // Far deeper than the stack would allow if the tree were built before checking.
        #expect(throws: EncodingError.self) { try encoder.encode(chain(200_000)) }
    }

    @Test func singleValueWrappersDontCountAsDepth() throws {
        // A single-value container adds no nesting level on the wire.
        struct Wrapper: Encodable {
            let node: Node
            func encode(to e: Encoder) throws { var c = e.singleValueContainer(); try c.encode(node) }
        }
        _ = try encoder.encode(Wrapper(node: chain(64)))
        _ = try encoder.encode([Wrapper(node: chain(63))])
        #expect(throws: EncodingError.self) { try encoder.encode([Wrapper(node: chain(64))]) }
    }

    @Test func customEncodeDepth() throws {
        let deepEncoder = SnowedEncoder(); deepEncoder.maxDepth = 100
        let deepDecoder = SnowedDecoder(); deepDecoder.maxDepth = 100
        #expect(try deepDecoder.decode(Node.self, from: try deepEncoder.encode(chain(100))) == chain(100))
        #expect(throws: EncodingError.self) { try deepEncoder.encode(chain(101)) }
    }
}
