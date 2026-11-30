import Testing
import Foundation
@testable import Snowed

private let nfcE = "\u{E9}"          // é, 2 UTF-8 bytes
private let nfdE = "e\u{301}"        // e + combining acute, 3 UTF-8 bytes
private let kelvin = "\u{212A}"      // Kelvin sign; NFC is ASCII "K"
private let qa = "\u{958}"           // Devanagari QA: 3 bytes, NFC is 6 bytes

/// An object with keys written byte-for-byte as given (as another implementation might).
private func rawObject(_ keys: [String]) -> Data {
    var d = Data([0x80])
    for (i, k) in keys.enumerated() {
        let b = Array(k.utf8)
        d.append(UInt8(b.count)); d.append(contentsOf: b)
        d.append(0x04); d.append(contentsOf: withUnsafeBytes(of: Int64(i).littleEndian, Array.init))
    }
    d.append(0x00)
    return d
}

private func rawKeys(_ data: Data) throws -> [[UInt8]] {
    // Key bytes as written, read straight from the wire (Swift String equality would hide the form).
    var keys: [[UInt8]] = []
    var i = 1
    while data[i] != 0 {
        let n = Int(data[i]); keys.append(Array(data[(i + 1)...(i + n)])); i += 1 + n
        let t = data[i]; i += 1
        if t == 0x04 || t == 0x05 || t == 0x08 { i += 8 }
        else if t == 0x00 || t == 0x02 || t == 0x03 { }
        else { Issue.record("unexpected value type \(t)"); return keys }
    }
    return keys
}

private struct Cafe: Codable, Equatable { var café: Int }

private struct TwoKeys: Encodable {
    enum K: String, CodingKey { case nfc = "\u{E9}", nfd = "e\u{301}" }
    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: K.self)
        try c.encode(1, forKey: .nfc)
        try c.encode(2, forKey: .nfd)
    }
}

private struct Priced: Codable, Equatable { var price: SnowedDecimal }
private struct PricedNative: Codable, Equatable { var price: Decimal }

private func decimalBytes(_ s: String) -> Data {
    var d = Data([0x80, 0x05]); d.append(contentsOf: Array("price".utf8)); d.append(0x12)
    d.append(contentsOf: withUnsafeBytes(of: UInt64(s.utf8.count).littleEndian, Array.init))
    d.append(contentsOf: Array(s.utf8)); d.append(0x00)
    return d
}

@Suite("Key normalization and decimals")
struct KeyAndDecimalTests {

    let encoder = SnowedEncoder()
    let decoder = SnowedDecoder()

    // MARK: - §6.1 NFC keys

    @Test func nfdKeyDecodesAsNfc() throws {
        guard case .object(let o) = try decoder.decode(from: rawObject(["caf" + nfdE])) else { Issue.record("not an object"); return }
        #expect(o.keys.map { Array($0.utf8) } == [Array(("caf" + nfcE).utf8)])
        #expect(try decoder.decode(Cafe.self, from: rawObject(["caf" + nfdE])) == Cafe(café: 0))
    }

    @Test func encoderWritesNfc() throws {
        let bytes = try encoder.encode(SnowedValue.object(["caf" + nfdE: .int64(1)]))
        #expect(try rawKeys(bytes) == [Array(("caf" + nfcE).utf8)])
        #expect(try rawKeys(try encoder.encode(SnowedValue.object([kelvin: .null]))) == [Array("K".utf8)])
    }

    @Test(arguments: [[nfcE, nfdE], [nfdE, nfcE], ["K", kelvin]])
    func decodeCollisionFails(_ keys: [String]) {
        #expect(throws: DecodingError.self) { try decoder.decode(from: rawObject(keys)) }
        #expect(throws: DecodingError.self) { try decoder.decode([String: Int].self, from: rawObject(keys)) }
    }

    @Test func identicalDuplicatesStillLastWins() throws {
        #expect(try decoder.decode([String: Int].self, from: rawObject([nfdE, nfdE])) == [nfcE: 1])
    }

    @Test func encodeCollisionFails() {
        #expect(throws: EncodingError.self) { try encoder.encode(TwoKeys()) }
    }

    @Test func lengthLimitAppliesToNfcForm() throws {
        _ = try encoder.encode(SnowedValue.object([String(repeating: nfdE, count: 86): .null]))     // 258 bytes as NFD, 172 as NFC
        #expect(throws: EncodingError.self) { try encoder.encode(SnowedValue.object([String(repeating: qa, count: 85): .null])) } // 255 → 510
    }

    @Test func dictionaryKeysAreValuesAndKeepTheirForm() throws {
        // A Dictionary is a map (0x41): its String keys are values, so the NFD form is kept.
        let bytes = try encoder.encode(["caf" + nfdE: 1])
        guard case .keyValueArray(let pairs) = try decoder.decode(from: bytes), case .string(let k) = pairs.first?.key
        else { Issue.record("not a Key-Value Array"); return }
        #expect(Array(k.utf8) == Array(("caf" + nfdE).utf8))
        // Long keys are fine as values.
        let long = [String(repeating: "x", count: 300): 1]
        #expect(try decoder.decode([String: Int].self, from: try encoder.encode(long)) == long)
    }

    @Test func decodedKeyMustFitAfterNfc() throws {
        #expect(throws: DecodingError.self) { try decoder.decode(from: rawObject([String(repeating: qa, count: 85)])) } // 255 → 510
        _ = try decoder.decode(from: rawObject([String(repeating: nfdE, count: 85)]))                                  // 255 → 170
    }

    // MARK: - §5.9 finite and exact decimals

    @Test func nanIsRejected() {
        #expect(throws: EncodingError.self) { try encoder.encode(Decimal.nan) }
        #expect(throws: EncodingError.self) { try encoder.encode(PricedNative(price: .nan)) }
        #expect(SnowedDecimal(Decimal.nan) == nil)
        #expect(SnowedDecimal("NaN") == nil)
        #expect(SnowedDecimal("Infinity") == nil)
    }

    @Test func snowedDecimalHoldsAnyValue() throws {
        let fifty = "123456789012345678901234567890123456789012345678.5"
        #expect(try decoder.decode(Priced.self, from: decimalBytes(fifty)).price.value == fifty)
        let huge = "1" + String(repeating: "0", count: 200)
        #expect(try decoder.decode(Priced.self, from: decimalBytes(huge)).price.value == huge)
        // Round-trips byte for byte.
        let p = Priced(price: SnowedDecimal(fifty)!)
        #expect(try encoder.encode(p) == decimalBytes(fifty))
        guard case .object(let o) = try decoder.decode(from: decimalBytes(fifty)), case .decimal(let d)? = o["price"]
        else { Issue.record("not a decimal"); return }
        #expect(d.value == fifty)
    }

    @Test(arguments: ["123456789012345678901234567890123456789012345678.5", "1" + String(repeating: "0", count: 200),
                      "0." + String(repeating: "0", count: 199) + "1"])
    func inexactDecimalFailsInsteadOfRounding(_ text: String) {
        #expect(throws: DecodingError.self) { try decoder.decode(PricedNative.self, from: decimalBytes(text)) }
        #expect(SnowedDecimal(text)!.decimalValue == nil)
    }

    @Test func exactDecimalsStillDecode() throws {
        let max38 = "12345678901234567890123456789012345678"
        #expect(try decoder.decode(PricedNative.self, from: decimalBytes(max38)).price == Decimal(string: max38)!)
        #expect(try decoder.decode(PricedNative.self, from: decimalBytes("-1.25")).price == Decimal(string: "-1.25")!)
    }

    @Test func canonicalization() {
        #expect(SnowedDecimal("-001.500")?.value == "-1.5")
        #expect(SnowedDecimal("-0.000")?.value == "0")
        #expect(SnowedDecimal("1e5") == nil)
        #expect(SnowedDecimal(".5") == nil)
    }

    @Test func jsonCodableIsTheString() throws {
        let json = try JSONEncoder().encode(Priced(price: SnowedDecimal("1.5")!))
        #expect(String(data: json, encoding: .utf8) == #"{"price":"1.5"}"#)
        #expect(try JSONDecoder().decode(Priced.self, from: json) == Priced(price: SnowedDecimal("1.5")!))
    }
}
