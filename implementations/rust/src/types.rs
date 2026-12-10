//! Type indicator byte classification (§4.3–§4.5), shared by the value
//! codec and the serde codec. Every decoder asks [`layout`] how to parse a
//! byte read where a value is expected.

/// The Document Header marker (§7.3).
pub(crate) const HEADER: u8 = 0xFE;
/// The Sentinel (§5.13).
pub(crate) const SENTINEL: u8 = 0xFF;

/// The Document Header revision the 0.4 target writes (§7.3).
pub(crate) const REVISION_0_4: u64 = 1;

/// Binary-family subtypes, as their fixed-length (legacy) type bytes. The
/// varuint form of each is 0x80 higher (§5.7.1).
pub(crate) const BINARY: u8 = 0x10;
pub(crate) const STRING: u8 = 0x11;
pub(crate) const DECIMAL: u8 = 0x12;
pub(crate) const UUID: u8 = 0x13;

/// How a type indicator byte is parsed where a value is expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// 0x00–0x03: no payload (Null, Booleans, unknown 0x01).
    Null,
    /// 0x04–0x07: 8-byte little-endian integer.
    Int,
    /// 0x08–0x0F: 8-byte IEEE 754 double.
    Float,
    /// The Binary family, either form (§5.7, §5.7.1). `subtype` is the
    /// fixed-length type byte (0x10–0x3F; 0x11 String, 0x12 Decimal, 0x13
    /// UUID, anything else Binary), and `varuint` says which length form
    /// follows: a minimal `varuint` (0x90–0xAF) or 8 bytes LE (0x10–0x3F).
    Binary { subtype: u8, varuint: bool },
    /// 0x40–0x7F: Array family (0x41 is the Key-Value Array).
    Array,
    /// 0x80–0x8F: Object family.
    Object,
    /// 0xFF.
    Sentinel,
    /// 0xFE: valid only before the root value (§7.3).
    Header,
    /// 0xB0–0xDF and 0xF0–0xFD (reserved) and 0xE0–0xEF (Vector element
    /// types): never valid where a value is expected (§4.5).
    Reserved,
}

/// Classifies a type indicator byte read where a value is expected.
pub(crate) const fn layout(b: u8) -> Layout {
    match b {
        0x00..=0x03 => Layout::Null,
        0x04..=0x07 => Layout::Int,
        0x08..=0x0F => Layout::Float,
        0x10..=0x3F => Layout::Binary { subtype: b, varuint: false },
        0x40..=0x7F => Layout::Array,
        0x80..=0x8F => Layout::Object,
        // 0x94 (Vector, §5.14) is still a draft and isn't implemented: it
        // rounds down to Binary like any other unknown subtype.
        0x90..=0xAF => Layout::Binary { subtype: b - 0x80, varuint: true },
        0xB0..=0xFD => Layout::Reserved,
        HEADER => Layout::Header,
        SENTINEL => Layout::Sentinel,
    }
}
