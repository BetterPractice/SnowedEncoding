//! Minimal unsigned LEB128 (`varuint`, §3.3): the length field of the
//! varuint Binary family (0x90–0xAF: Binary, String, Decimal, UUID and
//! unknown subtypes) and the Document Header revision (§7.3).

use alloc::vec::Vec;

/// The longest valid `varuint`: 64 bits in 7-bit groups.
pub(crate) const MAX_LEN: usize = 10;

/// Why a `varuint` couldn't be read (§3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VarUintError {
    /// Input ended while the continuation bit was still set.
    Truncated,
    /// A multi-byte encoding whose final byte is 0x00 (padding).
    NonMinimal,
    /// More than 10 bytes, or a 10th byte above 0x01: the value exceeds
    /// 2⁶⁴ − 1.
    Overflow,
}

/// Appends the shortest `varuint` encoding of `value` to `out`.
pub(crate) fn write(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Reads one `varuint` from the start of `data`. Returns the value and the
/// number of bytes it took. Rejects non-minimal, overflowing and truncated
/// encodings.
pub(crate) fn read(data: &[u8]) -> Result<(u64, usize), VarUintError> {
    let mut value: u64 = 0;
    for i in 0..MAX_LEN {
        let byte = *data.get(i).ok_or(VarUintError::Truncated)?;
        if i == MAX_LEN - 1 && byte > 0x01 {
            // The 10th byte holds bit 63 only; anything else, including a
            // set continuation bit, overflows.
            return Err(VarUintError::Overflow);
        }
        value |= u64::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            if byte == 0 && i > 0 {
                return Err(VarUintError::NonMinimal);
            }
            return Ok((value, i + 1));
        }
    }
    // Unreachable: the 10th byte either overflowed or ended the encoding.
    Err(VarUintError::Overflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn enc(v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        write(v, &mut out);
        out
    }

    #[test]
    fn boundary_values() {
        let cases: &[(u64, &[u8])] = &[
            (0, &[0x00]),
            (5, &[0x05]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (300, &[0xAC, 0x02]),
            (16_383, &[0xFF, 0x7F]),
            (16_384, &[0x80, 0x80, 0x01]),
            (u64::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01]),
        ];
        for &(value, bytes) in cases {
            assert_eq!(enc(value), bytes, "encode {value}");
            assert_eq!(read(bytes), Ok((value, bytes.len())), "decode {value}");
        }
    }

    #[test]
    fn round_trips_every_length() {
        for shift in 0..64 {
            for v in [1u64 << shift, (1u64 << shift) - 1, (1u64 << shift) + 1] {
                let bytes = enc(v);
                assert_eq!(read(&bytes), Ok((v, bytes.len())));
            }
        }
    }

    #[test]
    fn stops_at_end_of_encoding() {
        assert_eq!(read(&[0x80, 0x01, 0xAA, 0xBB]), Ok((128, 2)));
    }

    #[test]
    fn rejects_non_minimal() {
        assert_eq!(read(&[0x85, 0x00]), Err(VarUintError::NonMinimal));
        assert_eq!(read(&[0x80, 0x00]), Err(VarUintError::NonMinimal));
        assert_eq!(read(&[0x90, 0x00]), Err(VarUintError::NonMinimal));
        assert_eq!(read(&[0xFF, 0x80, 0x00]), Err(VarUintError::NonMinimal));
        let mut padded = vec![0x80; 9];
        padded.push(0x00);
        assert_eq!(read(&padded), Err(VarUintError::NonMinimal));
    }

    #[test]
    fn rejects_overflow() {
        // 10th byte above 0x01.
        let mut big = vec![0xFF; 9];
        big.push(0x02);
        assert_eq!(read(&big), Err(VarUintError::Overflow));
        // 10th byte with the continuation bit: an 11-byte encoding.
        let mut long = vec![0x80; 10];
        long.push(0x01);
        assert_eq!(read(&long), Err(VarUintError::Overflow));
        let mut cont = vec![0xFF; 9];
        cont.push(0x81);
        assert_eq!(read(&cont), Err(VarUintError::Overflow));
    }

    #[test]
    fn rejects_truncation() {
        assert_eq!(read(&[]), Err(VarUintError::Truncated));
        assert_eq!(read(&[0x80]), Err(VarUintError::Truncated));
        assert_eq!(read(&[0xFF, 0xFF]), Err(VarUintError::Truncated));
        assert_eq!(read(&[0xFF; 9]), Err(VarUintError::Truncated));
    }
}
