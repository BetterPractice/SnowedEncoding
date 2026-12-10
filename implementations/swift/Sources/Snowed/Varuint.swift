/// Minimal unsigned LEB128 ("varuint", spec §3.3) — the length field of the
/// varuint Binary family (0x90–0xAF: Binary, String, Decimal, UUID and unknown
/// subtypes) and the Document Header revision (§7.3). The fixed-length family
/// (0x10–0x3F) uses an 8-byte little-endian length instead.
///
/// 7 bits per byte, least significant group first; the high bit (0x80) is set
/// on every byte except the last. A `UInt64` takes 1 to 10 bytes.
enum Varuint {

    /// Why a byte sequence is not a valid varuint.
    enum ReadError: Error, Equatable {
        /// Input ended while the continuation bit was set.
        case truncated
        /// More than 10 bytes, or a 10th byte greater than 0x01.
        case overflow
        /// A final 0x00 byte in an encoding longer than one byte.
        case nonMinimal
    }

    /// Appends the shortest encoding of `value`.
    @inline(__always)
    static func append(_ value: UInt64, to out: inout [UInt8]) {
        var v = value
        while v >= 0x80 {
            out.append(UInt8(truncatingIfNeeded: v) | 0x80)
            v >>= 7
        }
        out.append(UInt8(v))
    }

    /// The shortest encoding of `value`.
    static func encode(_ value: UInt64) -> [UInt8] {
        var out: [UInt8] = []
        append(value, to: &out)
        return out
    }

    /// Reads a varuint from `bytes` at `offset`, advancing `offset` past it on
    /// success. Throws ``ReadError``; on failure `offset` is left unchanged.
    static func read(_ bytes: [UInt8], at offset: inout Int) throws -> UInt64 {
        var result: UInt64 = 0
        var i = offset
        var shift: UInt64 = 0
        var count = 0
        while true {
            guard i < bytes.count else { throw ReadError.truncated }
            let byte = bytes[i]
            i += 1
            count += 1
            if count == 10 {
                // The 10th byte holds bit 63 only, and must be the last byte.
                guard byte <= 0x01 else { throw ReadError.overflow }
            }
            result |= UInt64(byte & 0x7F) << shift
            if byte & 0x80 == 0 {
                if count > 1 && byte == 0x00 { throw ReadError.nonMinimal }
                offset = i
                return result
            }
            shift += 7
        }
    }
}
