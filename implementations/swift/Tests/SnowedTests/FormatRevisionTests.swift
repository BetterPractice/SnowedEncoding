import Testing
import Foundation
@testable import Snowed

private func hex(_ d: Data) -> String { d.map { String(format: "%02X", $0) }.joined(separator: " ") }
private func bytes(_ hex: String) -> Data { Data(hex.split(separator: " ").map { UInt8($0, radix: 16)! }) }
private func le64(_ n: Int) -> [UInt8] { withUnsafeBytes(of: UInt64(n).littleEndian, Array.init) }

private let uuid = UUID(uuidString: "550E8400-E29B-41D4-A716-446655440000")!
private let uuidHex = "55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00"

private struct Blobs: Codable, Equatable {
    var data: Data
    var text: String
    var price: Decimal
    var id: UUID
}

private let blobs = Blobs(data: Data([0xDE, 0xAD]), text: "hi", price: Decimal(string: "1.5")!, id: uuid)

private struct Named: Codable, Equatable { var name: String }

/// Spec 0.4: the two Binary-family forms (§5.7, §5.7.1), reserved bytes (§4.5),
/// the Document Header (§7.3) and encoding targets (§7.4).
@Suite("Format revision 0.4")
struct FormatRevisionTests {

    let decoder = SnowedDecoder()

    // MARK: - Both Binary-family forms decode identically

    static let forms: [(fixed: String, varuint: String, value: SnowedValue)] = [
        ("10 02 00 00 00 00 00 00 00 DE AD", "90 02 DE AD", .binary(Data([0xDE, 0xAD]))),
        ("11 02 00 00 00 00 00 00 00 68 69", "91 02 68 69", .string("hi")),
        ("12 03 00 00 00 00 00 00 00 31 2E 35", "92 03 31 2E 35", .decimal(SnowedDecimal("1.5")!)),
        ("13 10 00 00 00 00 00 00 00 " + uuidHex, "93 10 " + uuidHex, .uuid(uuid)),
        ("3F 01 00 00 00 00 00 00 00 7A", "AF 01 7A", .binary(Data([0x7A]))),   // unknown subtypes
    ]

    @Test func bothFormsDecodeToTheSameValue() throws {
        for form in Self.forms {
            #expect(try decoder.decode(from: bytes(form.fixed)) == form.value, "\(form.fixed)")
            #expect(try decoder.decode(from: bytes(form.varuint)) == form.value, "\(form.varuint)")
        }
    }

    @Test func formsMixInOneDocument() throws {
        // An array holding "hi" in each form, after a header.
        let doc = bytes("FE 01 40 91 02 68 69 11 02 00 00 00 00 00 00 00 68 69 FF")
        #expect(try decoder.decode(from: doc) == .array([.string("hi"), .string("hi")]))
        #expect(try decoder.decode([String].self, from: doc) == ["hi", "hi"])
    }

    @Test func formsMustFollowTheSameRules() {
        for bad in [
            "11 01 00 00 00 00 00 00 00 FF",                        // invalid UTF-8
            "12 01 00 00 00 00 00 00 00 78",                        // not a decimal
            "13 04 00 00 00 00 00 00 00 01 02 03 04",               // UUID length 4
            "10 05 00 00 00 00 00 00 00 01 02",                     // length past end
            "10 02 00 00 00",                                       // truncated length
        ] {
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.decode(from: bytes(bad)) }
        }
    }

    @Test func typedDecodingReadsEitherForm() throws {
        for target in SnowedEncoder.Target.allCases {
            let encoder = SnowedEncoder()
            encoder.target = target
            #expect(try decoder.decode(Blobs.self, from: try encoder.encode(blobs)) == blobs, "\(target)")
        }
        // Root natives in the fixed-length form.
        #expect(try decoder.decode(Data.self, from: bytes("10 02 00 00 00 00 00 00 00 DE AD")) == Data([0xDE, 0xAD]))
        #expect(try decoder.decode(String.self, from: bytes("11 02 00 00 00 00 00 00 00 68 69")) == "hi")
        #expect(try decoder.decode(Decimal.self, from: bytes("12 03 00 00 00 00 00 00 00 31 2E 35")) == Decimal(string: "1.5")!)
        #expect(try decoder.decode(UUID.self, from: bytes("13 10 00 00 00 00 00 00 00 " + uuidHex)) == uuid)
    }

    // MARK: - Encoding targets (§7.4)

    @Test func defaultTargetWritesHeaderAndVaruintLengths() throws {
        let encoder = SnowedEncoder()
        #expect(encoder.target == .v0_4)
        #expect(encoder.suppressDocumentHeader == false)
        #expect(hex(try encoder.encode(SnowedValue.string("hi"))) == "FE 01 91 02 68 69")
        #expect(hex(try encoder.encode(SnowedValue.null)) == "FE 01 00")
        #expect(hex(try encoder.encode(SnowedValue.array([.binary(Data([1])), .uuid(uuid), .decimal(SnowedDecimal("-2")!)])))
                == "FE 01 40 90 01 01 93 10 \(uuidHex) 92 02 2D 32 FF")
    }

    @Test func target03WritesFixedLengthsAndNoHeader() throws {
        let encoder = SnowedEncoder()
        encoder.target = .v0_3
        #expect(hex(try encoder.encode(SnowedValue.string("hi"))) == "11 02 00 00 00 00 00 00 00 68 69")
        #expect(hex(try encoder.encode(SnowedValue.binary(Data()))) == "10 00 00 00 00 00 00 00 00")
        #expect(hex(try encoder.encode(SnowedValue.decimal(SnowedDecimal("1.5")!))) == "12 03 00 00 00 00 00 00 00 31 2E 35")
        #expect(hex(try encoder.encode(uuid)) == "13 10 00 00 00 00 00 00 00 " + uuidHex)
        #expect(hex(try encoder.encode(SnowedValue.int64(1))) == "04 01 00 00 00 00 00 00 00")
        // A 300-byte payload: the length is 8 bytes LE, never a varuint.
        let big = try encoder.encode(Data(repeating: 7, count: 300))
        #expect(Array(big.prefix(9)) == [0x10] + le64(300))
        // Suppressing the header changes nothing for 0.3.
        encoder.suppressDocumentHeader = true
        #expect(hex(try encoder.encode(SnowedValue.string("hi"))) == "11 02 00 00 00 00 00 00 00 68 69")
    }

    @Test func target03TypedOutput() throws {
        let encoder = SnowedEncoder()
        encoder.target = .v0_3
        let out = try encoder.encode(blobs)
        #expect(out.first == 0x80)
        #expect(!out.contains(0x90) && !out.contains(0x91) && !out.contains(0x92) && !out.contains(0x93))
        #expect(try decoder.decode(from: out) == .object([
            "data": .binary(Data([0xDE, 0xAD])), "text": .string("hi"),
            "price": .decimal(SnowedDecimal("1.5")!), "id": .uuid(uuid),
        ]))
    }

    @Test func headerSuppression() throws {
        let encoder = SnowedEncoder()
        encoder.suppressDocumentHeader = true
        #expect(hex(try encoder.encode(SnowedValue.string("hi"))) == "91 02 68 69")
        #expect(hex(try encoder.encode(Named(name: "a"))) == "80 04 6E 61 6D 65 91 01 61 00")
    }

    @Test func targetsAreOnlyKnownVersions() {
        #expect(SnowedEncoder.Target(rawValue: "0.4") == .v0_4)
        #expect(SnowedEncoder.Target(rawValue: "0.3") == .v0_3)
        for bad in ["0.5", "0.2", "1.0", "", "0.4.0", "v0.4", " 0.4"] {
            #expect(SnowedEncoder.Target(rawValue: bad) == nil, "\(bad)")
        }
        #expect(SnowedEncoder.Target.allCases.map(\.rawValue) == ["0.4", "0.3"])
    }

    // MARK: - Exactly one header

    /// Nested values, `superEncoder`, a custom `encode(to:)` and a nested `SnowedEncoder` call.
    private struct Custom: Encodable {
        func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: _SnowedKey.self)
            try c.encode([Named(name: "x")], forKey: _SnowedKey(stringValue: "list"))
            try Named(name: "y").encode(to: c.superEncoder(forKey: _SnowedKey(stringValue: "sup")))
            // Bytes from a nested top-level encode are an opaque Binary payload, header and all.
            try c.encode(try SnowedEncoder().encode(Named(name: "z")), forKey: _SnowedKey(stringValue: "blob"))
        }
    }

    @Test func nestedAndCustomEncodePathsWriteOneHeader() throws {
        let encoder = SnowedEncoder()
        let out = try encoder.encode(Custom())
        #expect(Array(out.prefix(3)) == [0xFE, 0x01, 0x80])
        guard case .object(let o) = try decoder.decode(from: out) else { Issue.record("not an object"); return }
        #expect(o["list"] == .array([.object(["name": .string("x")])]))
        #expect(o["sup"] == .object(["name": .string("y")]))
        guard case .binary(let blob)? = o["blob"] else { Issue.record("blob is not Binary"); return }
        #expect(Array(blob.prefix(2)) == [0xFE, 0x01])
        #expect(try decoder.decode(Named.self, from: blob) == Named(name: "z"))
        // A reused encoder writes one header per document.
        #expect(try encoder.encode(Custom()) == out)
    }

    // MARK: - Document Header decoding (§7.3)

    @Test func headerRevisionsAreAccepted() throws {
        for (header, revision) in [("FE 00", 0), ("FE 01", 1), ("FE 02", 2), ("FE 7F", 127), ("FE 80 01", 128),
                                    ("FE FF FF FF FF FF FF FF FF FF 01", -1)] {
            let doc = bytes(header + " 04 2A 00 00 00 00 00 00 00")
            #expect(try decoder.decode(from: doc) == .int64(42), "\(header)")
            #expect(try decoder.decode(Int.self, from: doc) == 42, "\(header)")
            let expected = revision < 0 ? UInt64.max : UInt64(revision)
            #expect(try decoder.documentRevision(of: doc) == expected, "\(header)")
        }
        #expect(try decoder.documentRevision(of: bytes("04 2A 00 00 00 00 00 00 00")) == nil)
        #expect(try decoder.documentRevision(of: try SnowedEncoder().encode(1)) == 1)
        let legacy = SnowedEncoder(); legacy.target = .v0_3
        #expect(try decoder.documentRevision(of: try legacy.encode(1)) == nil)
    }

    @Test func malformedHeadersAreRejected() {
        for bad in [
            "FE",                   // no revision
            "FE 01",                // no root value
            "FE 80 01",             // revision 128, no root value
            "FE 80",                // truncated revision
            "FE 80 00 00",          // non-minimal revision
            "FE FF FF FF FF FF FF FF FF FF 02 00",   // revision overflows
            "FE 01 FE 01 00",       // second header straight after the first
            "FE 01 00 00",          // trailing bytes after the root value
            "",                     // empty input
        ] {
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.decode(from: bytes(bad)) }
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.decode(Int?.self, from: bytes(bad)) }
        }
        for bad in ["FE", "FE 01", "FE 80", "FE 80 00 00", ""] {
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.documentRevision(of: bytes(bad)) }
        }
    }

    @Test func headerIsRejectedInsideADocument() {
        for bad in [
            "40 FE 01 00 FF",                        // Array element
            "80 01 61 FE 01 00 00",                  // Object value
            "41 80 01 6B FE 01 00 01 76 00 00 FF",   // Key-Value Array key
            "41 80 01 6B 00 01 76 FE 01 00 00 FF",   // Key-Value Array value
            "41 FE 01 80 01 6B 00 01 76 00 00 FF",   // Key-Value Array pair
            "FE 01 40 FE 01 00 FF",                  // after a valid header
        ] {
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.decode(from: bytes(bad)) }
        }
    }

    // MARK: - Reserved and Vector-only bytes (§4.5)

    static let forbidden: [UInt8] = [0xB0, 0xC0, 0xDF, 0xE0, 0xE7, 0xEF, 0xF0, 0xFD]

    @Test(arguments: forbidden)
    func reservedAndVectorOnlyBytesAreRejected(_ b: UInt8) {
        let t = String(format: "%02X", b)
        for bad in [
            "\(t)",                                   // root
            "\(t) 00 00",                             // root, followed by would-be payload
            "FE 01 \(t)",                             // root after a header
            "40 \(t) FF",                             // Array element
            "80 01 61 \(t) 00",                       // Object value
            "41 80 01 6B \(t) 01 76 00 00 FF",        // Key-Value Array key
            "41 80 01 6B 00 01 76 \(t) 00 FF",        // Key-Value Array value
        ] {
            #expect(throws: DecodingError.self, "\(bad)") { try decoder.decode(from: bytes(bad)) }
        }
        // A typed decoder doesn't get to skip an unknown field holding one.
        let record = bytes("80 04 6E 61 6D 65 91 01 61 05 65 78 74 72 61 \(t) 00")
        #expect(throws: DecodingError.self) { try decoder.decode(Named.self, from: record) }
    }

    @Test func unknownFieldsInTheRoundDownRangesAreSkipped() throws {
        // 0x95 (unknown varuint Binary subtype) and 0x8F (unknown Object subtype) in an unknown field.
        let record = bytes("80 04 6E 61 6D 65 91 01 61 01 78 95 01 7A 01 79 8F 00 00")
        #expect(try decoder.decode(Named.self, from: record) == Named(name: "a"))
        #expect(try decoder.decode(from: bytes("8F 00")) == .object([:]))
    }

    // MARK: - Key-length position is unaffected

    @Test(arguments: [0x90, 0xB0, 0xC0, 0xE0, 0xFE, 0xFF] as [Int])
    func highKeyLengthsAreKeyLengths(_ length: Int) throws {
        let key = String(repeating: "k", count: length)
        var doc: [UInt8] = [0x80, UInt8(length)] + Array(key.utf8) + [0x03, 0x00]
        #expect(try decoder.decode(from: Data(doc)) == .object([key: .bool(true)]))
        doc = [0xFE, 0x01] + doc
        #expect(try decoder.decode(from: Data(doc)) == .object([key: .bool(true)]))
    }
}
