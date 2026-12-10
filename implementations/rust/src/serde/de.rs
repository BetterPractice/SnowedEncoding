use alloc::{collections::BTreeSet, format, string::String, string::ToString, vec::Vec};
use core::fmt;

use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};

use crate::keys::{normalize_key, NormalizeError};
use crate::serde::{DATETIME_TOKEN, DECIMAL_TOKEN, UUID_TOKEN};
use crate::types::{layout, Layout, DECIMAL, HEADER, STRING, UUID};

// ── Error ─────────────────────────────────────────────────────────────────────

/// Deserialization error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeError(String);

impl fmt::Display for DeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::error::Error for DeError {}

impl de::Error for DeError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        DeError(msg.to_string())
    }
}

// ── Public entry point ────────────────────────────────────────────────────────

/// Decodes Snowed binary bytes into a `Deserialize` value.
///
/// Object keys are normalized to NFC before they're matched against field
/// names (which are normalized too), and two keys in one object whose bytes
/// differ but which are equal after normalization are an error (§6.1).
/// Arrays and Objects nested deeper than [`crate::DEFAULT_MAX_DEPTH`] are
/// rejected; use [`Deserializer::with_max_depth`] to change the limit.
///
/// Maps and records (§5.11.1): a map (`deserialize_map`) reads a Key-Value
/// Array (0x41), with each key deserialized as a value of the key type, or
/// an Object, with each key given to the key type as a string. A struct
/// reads an Object, or a Key-Value Array whose keys are all Strings: each
/// key is normalized to NFC and matched to the field names, and two keys
/// equal after normalization, or a key that isn't a String, are an error.
/// Two pairs whose keys are equal by Snowed type and value are an error.
/// Serde gives the deserializer no access to the target map, so keys that
/// differ on the wire but are equal to the target type (for example Int64
/// `1` and UInt64 `1` into a `BTreeMap<u64, _>`) aren't detected: the later
/// value replaces the earlier one.
///
/// The value may be preceded by a Document Header (§7.3), whatever revision
/// it names. Strings, bytes, decimals and UUIDs are read in either
/// Binary-family form, fixed-length (0x10–0x13) or `varuint` (0x90–0x93).
/// Reserved and Vector element type bytes are an error wherever a value is
/// expected, including in an unknown field being skipped (§4.5).
pub fn from_bytes<T: DeserializeOwned>(input: &[u8]) -> Result<T, DeError> {
    let mut de = Deserializer::new(input);
    let v = T::deserialize(&mut de)?;
    if !de.buf.is_empty() {
        return Err(DeError("trailing bytes".to_string()));
    }
    Ok(v)
}

// ── Cursor ────────────────────────────────────────────────────────────────────

/// A serde `Deserializer` that reads Snowed binary data.
///
/// A `Deserializer` reads one root value, with the Document Header before it,
/// if any (§7.3). To read a buffer that holds several values (§7.1), make a
/// new `Deserializer` from [`remaining`](Self::remaining) after each one:
///
/// ```
/// use serde::Deserialize;
/// use snowed::serde::{to_bytes, Deserializer};
///
/// let mut stream = to_bytes(&1u8).unwrap();
/// stream.extend(to_bytes("two").unwrap());
///
/// let mut de = Deserializer::new(&stream);
/// let one = u8::deserialize(&mut de).unwrap();
/// assert_eq!(de.header_revision(), Some(1));
/// let mut de = Deserializer::new(de.remaining());
/// let two = String::deserialize(&mut de).unwrap();
/// assert_eq!((one, two.as_str()), (1, "two"));
/// assert!(de.remaining().is_empty());
/// ```
pub struct Deserializer<'de> {
    pub(crate) buf: &'de [u8],
    depth: usize,
    max_depth: usize,
    /// Whether the root value hasn't been started yet, so a Document
    /// Header may still come.
    at_root: bool,
    /// The revision of the root's Document Header, once read.
    revision: Option<u64>,
}

impl<'de> Deserializer<'de> {
    pub fn new(buf: &'de [u8]) -> Self {
        Self::with_max_depth(buf, crate::DEFAULT_MAX_DEPTH)
    }

    /// Creates a deserializer that rejects Arrays and Objects nested deeper
    /// than `max_depth` (the root container is depth 1; §7.2).
    pub fn with_max_depth(buf: &'de [u8], max_depth: usize) -> Self {
        Self { buf, depth: 0, max_depth, at_root: true, revision: None }
    }

    /// The input not yet read. After a value is deserialized, this is
    /// everything after its root value.
    pub fn remaining(&self) -> &'de [u8] {
        self.buf
    }

    /// The revision named by the Document Header before the root value, or
    /// `None` if there was no header (or no value has been read yet). Any
    /// revision is accepted; it never changes how the value is parsed.
    pub fn header_revision(&self) -> Option<u64> {
        self.revision
    }

    /// Reads the Document Header, if one starts the input, before the root
    /// value is read. Called at the start of every `deserialize_*` method;
    /// it does something only the first time.
    fn root(&mut self) -> Result<(), DeError> {
        if !self.at_root {
            return Ok(());
        }
        self.at_root = false;
        if self.buf.first() == Some(&HEADER) {
            self.take_u8()?;
            self.revision = Some(self.take_varuint()?);
            if self.buf.is_empty() {
                return Err(DeError("Document Header is not followed by a root value".to_string()));
            }
        }
        Ok(())
    }

    /// Enters one container level, failing past `max_depth`. Paired with `leave`.
    fn enter(&mut self) -> Result<(), DeError> {
        if self.depth >= self.max_depth {
            return Err(DeError(format!("nesting depth exceeds maximum of {}", self.max_depth)));
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Runs `f` one container level deeper, failing past `max_depth`.
    fn nested<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, DeError>) -> Result<R, DeError> {
        if self.depth >= self.max_depth {
            return Err(DeError(format!("nesting depth exceeds maximum of {}", self.max_depth)));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn take_decimal(&mut self, b: u8) -> Result<&'de str, DeError> {
        let s = self.take_str(b)?;
        if !crate::decode::is_plain_decimal(s) {
            return Err(DeError(format!("invalid decimal string {:?}", s)));
        }
        Ok(s)
    }

    fn take(&mut self, n: usize) -> Result<&'de [u8], DeError> {
        if self.buf.len() < n {
            return Err(DeError("unexpected EOF".to_string()));
        }
        let (head, tail) = self.buf.split_at(n);
        self.buf = tail;
        Ok(head)
    }

    fn take_u8(&mut self) -> Result<u8, DeError> {
        Ok(self.take(1)?[0])
    }

    fn take_le64(&mut self) -> Result<u64, DeError> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
    }

    /// Reads a minimal `varuint` (§3.3), rejecting non-minimal, overflowing
    /// and truncated encodings.
    fn take_varuint(&mut self) -> Result<u64, DeError> {
        use crate::varuint::VarUintError;
        let (value, used) = crate::varuint::read(self.buf).map_err(|e| {
            DeError(
                match e {
                    VarUintError::Truncated => "unexpected EOF",
                    VarUintError::NonMinimal => "non-minimal varuint",
                    VarUintError::Overflow => "varuint overflows u64",
                }
                .to_string(),
            )
        })?;
        self.buf = &self.buf[used..];
        Ok(value)
    }

    /// Reads the length and payload of a Binary-family value whose type
    /// byte `b` was already read: a `varuint` length for 0x90–0xAF, an
    /// 8-byte LE length for 0x10–0x3F (§5.7.1).
    fn take_bytes(&mut self, b: u8) -> Result<&'de [u8], DeError> {
        let len = match layout(b) {
            Layout::Binary { varuint: true, .. } => self.take_varuint()?,
            Layout::Binary { varuint: false, .. } => self.take_le64()?,
            _ => return Err(DeError(format!("expected Binary-family, got 0x{:02X}", b))),
        };
        let len = usize::try_from(len)
            .map_err(|_| DeError("length overflow".to_string()))?;
        self.take(len)
    }

    /// Like [`take_bytes`](Self::take_bytes), as UTF-8.
    fn take_str(&mut self, b: u8) -> Result<&'de str, DeError> {
        let bytes = self.take_bytes(b)?;
        core::str::from_utf8(bytes).map_err(|_| DeError("invalid UTF-8".to_string()))
    }

    /// Reads a UUID payload (type byte `b` already read), which must be
    /// exactly 16 bytes in either form (§5.10).
    fn take_uuid(&mut self, b: u8) -> Result<&'de [u8], DeError> {
        let bytes = self.take_bytes(b)?;
        if bytes.len() != 16 {
            return Err(DeError(format!("UUID must be 16 bytes, got {}", bytes.len())));
        }
        Ok(bytes)
    }

    fn peek(&self) -> Result<u8, DeError> {
        self.buf.first().copied().ok_or_else(|| DeError("unexpected EOF".to_string()))
    }

    /// Reads an Object, matching its keys against `fields` (struct field
    /// names; empty for maps).
    fn deserialize_object<V: Visitor<'de>>(
        &mut self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.root()?;
        let b = self.take_u8()?;
        if b == 0x41 {
            return self.nested(|de| visitor.visit_map(KvMapAccess::new(de, Some(fields))));
        }
        if Deserializer::base_type(b) != 0x80 {
            return Err(DeError(format!("expected Object or Key-Value Array, got 0x{:02X}", b)));
        }
        self.nested(|de| visitor.visit_map(MapAccess::new(de, fields)))
    }

    /// The base type of a type byte (forward-compat rule, §4.4): 0x00,
    /// 0x04, 0x08, 0x10 (both Binary-family forms), 0x40, 0x80 or 0xFF.
    /// Booleans are 0x04 here. Reserved bytes, Vector element types and the
    /// Document Header have no base type and are returned unchanged, so they
    /// match none of these and every caller rejects them.
    fn base_type(b: u8) -> u8 {
        match layout(b) {
            Layout::Null if b >= 0x02 => 0x04, // Booleans
            Layout::Null => 0x00,
            Layout::Int => 0x04,
            Layout::Float => 0x08,
            Layout::Binary { .. } => 0x10,
            Layout::Array => 0x40,
            Layout::Object => 0x80,
            Layout::Sentinel => 0xFF,
            Layout::Header | Layout::Reserved => b,
        }
    }

    /// The fixed-length subtype (0x10–0x3F) of a Binary-family type byte, of
    /// either form, or `None` for any other byte.
    fn binary_subtype(b: u8) -> Option<u8> {
        match layout(b) {
            Layout::Binary { subtype, .. } => Some(subtype),
            _ => None,
        }
    }

    /// The error for a byte that can't start a value at all (§4.5, §7.3).
    fn invalid_type(b: u8) -> DeError {
        match layout(b) {
            Layout::Header => DeError("Document Header (0xFE) is only allowed before the root value".to_string()),
            Layout::Reserved => DeError(format!("reserved type byte 0x{:02X}", b)),
            _ => DeError(format!("unexpected type byte 0x{:02X}", b)),
        }
    }

    /// Read and discard one complete value (used in deserialize_ignored_any).
    fn skip_value(&mut self) -> Result<(), DeError> {
        let b = self.take_u8()?;
        match Self::base_type(b) {
            0x00 => Ok(()),
            0x04 if b <= 0x03 => Ok(()), // Booleans
            0x04 => { self.take(8)?; Ok(()) }
            0x08 => { self.take(8)?; Ok(()) }
            0x10 if Self::binary_subtype(b) == Some(UUID) => { self.take_uuid(b)?; Ok(()) }
            0x10 => { self.take_bytes(b)?; Ok(()) }
            0x40 => self.nested(|de| loop {
                if de.peek()? == 0xFF { de.take_u8()?; return Ok(()); }
                de.skip_value()?;
            }),
            0x80 => self.nested(|de| loop {
                let klen = de.take_u8()? as usize;
                if klen == 0 { return Ok(()); }
                de.take(klen)?;
                // A Sentinel in value position ends the object; the
                // dangling key is discarded (§5.12).
                if de.peek()? == 0xFF { de.take_u8()?; return Ok(()); }
                de.skip_value()?;
            }),
            _ => Err(Self::invalid_type(b)),
        }
    }
}

// ── Deserializer trait impl ───────────────────────────────────────────────────

impl<'de> de::Deserializer<'de> for &mut Deserializer<'de> {
    type Error = DeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        let b = self.take_u8()?;
        match Deserializer::base_type(b) {
            0x00 => visitor.visit_unit(),
            0x04 => match b {
                0x02 => visitor.visit_bool(false),
                0x03 => visitor.visit_bool(true),
                _    => visitor.visit_i64(self.take_le64()? as i64),
            },
            0x08 => {
                let f = f64::from_bits(self.take_le64()?);
                visitor.visit_f64(f)
            }
            0x10 => match Deserializer::binary_subtype(b) {
                Some(STRING)  => { let s = self.take_str(b)?; visitor.visit_borrowed_str(s) }
                Some(DECIMAL) => { let s = self.take_decimal(b)?; visitor.visit_borrowed_str(s) }
                Some(UUID)    => { let bs = self.take_uuid(b)?; visitor.visit_borrowed_bytes(bs) }
                _             => { let bs = self.take_bytes(b)?; visitor.visit_borrowed_bytes(bs) }
            },
            0x40 if b == 0x41 => self.nested(|de| visitor.visit_map(KvMapAccess::new(de, None))),
            0x40 => self.nested(|de| visitor.visit_seq(SeqAccess { de, done: false })),
            0x80 => self.nested(|de| visitor.visit_map(MapAccess::new(de, &[]))),
            _    => Err(Deserializer::invalid_type(b)),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        match self.take_u8()? {
            0x02 => visitor.visit_bool(false),
            0x03 => visitor.visit_bool(true),
            b    => Err(DeError(format!("expected Bool, got 0x{:02X}", b))),
        }
    }

    fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_i8(read_int64(self)? as i8)
    }
    fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_i16(read_int64(self)? as i16)
    }
    fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_i32(read_int64(self)? as i32)
    }
    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_i64(read_int64(self)?)
    }
    fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_u8(read_uint64(self)? as u8)
    }
    fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_u16(read_uint64(self)? as u16)
    }
    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_u32(read_uint64(self)? as u32)
    }
    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_u64(read_uint64(self)?)
    }
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_f32(read_float64(self)? as f32)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_f64(read_float64(self)?)
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        let s = read_str(self)?;
        let mut chars = s.chars();
        let c = chars.next().ok_or_else(|| DeError("empty string for char".to_string()))?;
        if chars.next().is_some() {
            return Err(DeError("multi-char string for char".to_string()));
        }
        visitor.visit_char(c)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_borrowed_str(read_str(self)?)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        let b = self.take_u8()?;
        visitor.visit_borrowed_bytes(self.take_bytes(b)?)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        if self.peek()? == 0x00 {
            self.take_u8()?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        let b = self.take_u8()?;
        if b != 0x00 {
            return Err(DeError(format!("expected Null (0x00), got 0x{:02X}", b)));
        }
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.root()?;
        match name {
            UUID_TOKEN => {
                let b = self.take_u8()?;
                if Deserializer::binary_subtype(b) != Some(UUID) {
                    return Err(DeError(format!("expected UUID (0x93 or 0x13), got 0x{:02X}", b)));
                }
                visitor.visit_borrowed_bytes(self.take_uuid(b)?)
            }
            DATETIME_TOKEN => {
                let b = self.take_u8()?;
                if b != 0x09 {
                    return Err(DeError(format!("expected DateTime (0x09), got 0x{:02X}", b)));
                }
                visitor.visit_f64(f64::from_bits(self.take_le64()?))
            }
            DECIMAL_TOKEN => {
                let b = self.take_u8()?;
                if Deserializer::binary_subtype(b) != Some(DECIMAL) {
                    return Err(DeError(format!("expected Decimal (0x92 or 0x12), got 0x{:02X}", b)));
                }
                visitor.visit_borrowed_str(self.take_decimal(b)?)
            }
            _ => visitor.visit_newtype_struct(self),
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        let b = self.take_u8()?;
        if Deserializer::base_type(b) != 0x40 {
            return Err(DeError(format!("expected Array, got 0x{:02X}", b)));
        }
        self.nested(|de| visitor.visit_seq(SeqAccess { de, done: false }))
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        if self.peek()? == 0x41 {
            self.take_u8()?;
            return self.nested(|de| visitor.visit_map(KvMapAccess::new(de, None)));
        }
        let b = self.take_u8()?;
        if Deserializer::base_type(b) != 0x80 {
            return Err(DeError(format!("expected Key-Value Array or Object, got 0x{:02X}", b)));
        }
        self.nested(|de| visitor.visit_map(MapAccess::new(de, &[])))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_object(fields, visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.root()?;
        let peeked = self.peek()?;
        if Deserializer::binary_subtype(peeked) == Some(STRING) {
            self.take_u8()?;
            let s = self.take_str(peeked)?;
            visitor.visit_enum(s.into_deserializer())
        } else if Deserializer::base_type(peeked) == 0x80 {
            self.take_u8()?;
            self.nested(|de| visitor.visit_enum(EnumAccess { de, variants }))
        } else {
            Err(DeError(format!("expected String or Object for enum, got 0x{:02X}", peeked)))
        }
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.deserialize_str(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.root()?;
        self.skip_value()?;
        visitor.visit_unit()
    }
}

// ── Free helpers ──────────────────────────────────────────────────────────────

fn read_int64<'de>(de: &mut Deserializer<'de>) -> Result<i64, DeError> {
    de.root()?;
    let b = de.take_u8()?;
    match b {
        0x02 => Ok(0),
        0x03 => Ok(1),
        b if Deserializer::base_type(b) == 0x04 => Ok(de.take_le64()? as i64),
        _ => Err(DeError(format!("expected Int64/Bool, got 0x{:02X}", b))),
    }
}

fn read_uint64<'de>(de: &mut Deserializer<'de>) -> Result<u64, DeError> {
    de.root()?;
    let b = de.take_u8()?;
    match Deserializer::base_type(b) {
        0x04 => Ok(de.take_le64()?),
        _ => Err(DeError(format!("expected UInt64/Int64, got 0x{:02X}", b))),
    }
}

fn read_float64<'de>(de: &mut Deserializer<'de>) -> Result<f64, DeError> {
    de.root()?;
    let b = de.take_u8()?;
    if Deserializer::base_type(b) != 0x08 {
        return Err(DeError(format!("expected Float64, got 0x{:02X}", b)));
    }
    Ok(f64::from_bits(de.take_le64()?))
}

fn read_str<'de>(de: &mut Deserializer<'de>) -> Result<&'de str, DeError> {
    de.root()?;
    let b = de.take_u8()?;
    if Deserializer::base_type(b) != 0x10 {
        return Err(DeError(format!("expected String/Binary, got 0x{:02X}", b)));
    }
    de.take_str(b)
}

// ── Sequence access ───────────────────────────────────────────────────────────

struct SeqAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    done: bool,
}

impl<'de, 'a> de::SeqAccess<'de> for SeqAccess<'a, 'de> {
    type Error = DeError;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, DeError> {
        if self.done { return Ok(None); }
        if self.de.peek()? == 0xFF {
            self.de.take_u8()?;
            self.done = true;
            return Ok(None);
        }
        seed.deserialize(&mut *self.de).map(Some)
    }
}

impl Drop for SeqAccess<'_, '_> {
    /// When serde deserializes a fixed-length sequence (tuple, tuple struct)
    /// it stops calling `next_element_seed` after reading N elements without
    /// asking for the end-of-sequence `None`. The `0xFF` sentinel is therefore
    /// never consumed via the normal path. Consume it here so the buffer stays
    /// clean for the caller.
    fn drop(&mut self) {
        if !self.done && self.de.peek().ok() == Some(0xFF) {
            let _ = self.de.take_u8();
            self.done = true;
        }
    }
}

// ── Map access ────────────────────────────────────────────────────────────────

struct MapAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    done: bool,
    /// Field names the keys are matched against; empty for maps.
    fields: &'static [&'static str],
    /// Whether any field name is non-ASCII and so might not be in NFC.
    fields_need_normalizing: bool,
    /// Keys read so far, for collision detection (§6.1): raw bytes, and the
    /// normalized form when normalization changed it.
    keys: Vec<(&'de [u8], Option<String>)>,
    /// Whether any key so far was changed by normalization. Until one is,
    /// distinct raw keys can't collide.
    any_changed: bool,
}

impl<'a, 'de> MapAccess<'a, 'de> {
    fn new(de: &'a mut Deserializer<'de>, fields: &'static [&'static str]) -> Self {
        let fields_need_normalizing = fields.iter().any(|f| !f.is_ascii());
        Self { de, done: false, fields, fields_need_normalizing, keys: Vec::new(), any_changed: false }
    }
}

/// Reads one Object key: validates UTF-8 and normalizes it to NFC (§6.1).
/// Returns the raw bytes and the normalized key if normalization changed it.
fn read_key<'de>(
    de: &mut Deserializer<'de>,
    klen: usize,
) -> Result<(&'de [u8], &'de str, Option<String>), DeError> {
    let key_bytes = de.take(klen)?;
    let raw = core::str::from_utf8(key_bytes)
        .map_err(|_| DeError("object key is not valid UTF-8".to_string()))?;
    let normalized = normalize_key(raw).map_err(|e| match e {
        NormalizeError::NonAsciiWithoutNormalization => DeError(format!(
            "key {:?} is not ASCII and the unicode-normalization feature is disabled",
            raw
        )),
    })?;
    if let Some(n) = &normalized {
        if n.len() > 255 {
            // Every decoded key must be encodable again (§6.1).
            return Err(DeError(format!(
                "key {:?} is {} bytes after NFC normalization, over the 255-byte limit",
                raw,
                n.len()
            )));
        }
    }
    Ok((key_bytes, raw, normalized))
}

/// Maps a normalized key to the declared name it matches: a name declared
/// in a non-NFC form still matches the NFC key (§6.1).
fn match_name<'k>(key: &'k str, names: &'static [&'static str], need_normalizing: bool) -> &'k str {
    if need_normalizing && !names.contains(&key) {
        for name in names {
            if !name.is_ascii() {
                if let Ok(Some(n)) = normalize_key(name) {
                    if n == key {
                        return name;
                    }
                }
            }
        }
    }
    key
}

impl<'de, 'a> de::MapAccess<'de> for MapAccess<'a, 'de> {
    type Error = DeError;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, DeError> {
        if self.done { return Ok(None); }
        let klen = self.de.peek()? as usize;
        if klen == 0 {
            self.de.take_u8()?;
            self.done = true;
            return Ok(None);
        }
        self.de.take_u8()?; // consume length byte
        let (raw_bytes, raw, normalized) = read_key(self.de, klen)?;
        let changed = normalized.is_some();
        let key: &str = normalized.as_deref().unwrap_or(raw);
        if self.any_changed || changed {
            for (prev_raw, prev_norm) in &self.keys {
                let prev_key = match prev_norm {
                    Some(n) => n.as_bytes(),
                    None => prev_raw,
                };
                if prev_key == key.as_bytes() && *prev_raw != raw_bytes {
                    return Err(DeError(format!("keys collide after NFC normalization: {:?}", key)));
                }
            }
        }
        if self.de.peek()? == 0xFF {
            // A Sentinel in value position ends the object; the dangling key
            // is discarded (§5.12), as in `crate::decode`.
            self.de.take_u8()?;
            self.done = true;
            return Ok(None);
        }
        let key = match_name(key, self.fields, self.fields_need_normalizing);
        let k = seed.deserialize(key.into_deserializer())?;
        self.any_changed |= changed;
        self.keys.push((raw_bytes, normalized));
        Ok(Some(k))
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, DeError> {
        seed.deserialize(&mut *self.de)
    }
}

// ── Key-Value Array access ────────────────────────────────────────────────────

/// Reads a Key-Value Array (§5.11.1), whose 0x41 was already read, as a map
/// or, with `fields`, as a record.
struct KvMapAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    done: bool,
    /// Field names for a record; `None` for a map.
    fields: Option<&'static [&'static str]>,
    fields_need_normalizing: bool,
    /// Map: canonical encodings of the keys so far. Record: the
    /// NFC-normalized keys so far, as bytes.
    seen: BTreeSet<Vec<u8>>,
    /// The current pair's value, when it came before its key.
    pending_value: Option<&'de [u8]>,
}

impl<'a, 'de> KvMapAccess<'a, 'de> {
    fn new(de: &'a mut Deserializer<'de>, fields: Option<&'static [&'static str]>) -> Self {
        let fields_need_normalizing = fields.is_some_and(|f| f.iter().any(|f| !f.is_ascii()));
        Self { de, done: false, fields, fields_need_normalizing, seen: BTreeSet::new(), pending_value: None }
    }

    /// Reads a pair Object key name, which must be exactly `expected`, and
    /// checks that a value follows.
    fn expect_name(&mut self, expected: u8) -> Result<(), DeError> {
        match self.read_name()? {
            Some(name) if name == expected => Ok(()),
            _ => Err(DeError(format!(
                "Key-Value Array pair must have exactly the keys \"k\" and \"v\" (missing {:?})",
                expected as char
            ))),
        }
    }

    /// Reads a pair Object key name: `Some(b'k')`, `Some(b'v')`, or `None`
    /// at the terminator; anything else is an error. A Sentinel in the value
    /// position after the name means the entry has no value: an error.
    fn read_name(&mut self) -> Result<Option<u8>, DeError> {
        let klen = self.de.take_u8()? as usize;
        if klen == 0 {
            return Ok(None);
        }
        let name = self.de.take(klen)?;
        let name = match name {
            b"k" => b'k',
            b"v" => b'v',
            _ => {
                return Err(DeError(format!(
                    "Key-Value Array pair has a key {:?} other than \"k\" and \"v\"",
                    core::str::from_utf8(name).unwrap_or("<invalid UTF-8>")
                )))
            }
        };
        if self.de.peek()? == 0xFF {
            return Err(DeError("Key-Value Array pair entry has no value".to_string()));
        }
        Ok(Some(name))
    }

    /// Deserializes the pair's key from the input.
    fn read_key<K: de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<K::Value, DeError> {
        match self.fields {
            None => {
                let start = self.de.buf;
                let k = seed.deserialize(&mut *self.de)?;
                let key_bytes = &start[..start.len() - self.de.buf.len()];
                let remaining = self.de.max_depth.saturating_sub(self.de.depth);
                let value = crate::decode_with_max_depth(key_bytes, remaining)
                    .map_err(|e| DeError(format!("invalid map key: {:?}", e)))?;
                let canonical = crate::encode::canonical_key(&value)
                    .map_err(|e| DeError(format!("invalid map key: {:?}", e)))?;
                if !self.seen.insert(canonical) {
                    return Err(DeError("duplicate key in Key-Value Array".to_string()));
                }
                Ok(k)
            }
            Some(fields) => {
                // A record reads only String keys, normalized to NFC (§6.1).
                let b = self.de.take_u8()?;
                if Deserializer::binary_subtype(b) != Some(STRING) {
                    return Err(DeError(format!(
                        "a record read from a Key-Value Array needs String keys, got type 0x{:02X}",
                        b
                    )));
                }
                let raw = self.de.take_str(b)?;
                let normalized = normalize_key(raw).map_err(|e| match e {
                    NormalizeError::NonAsciiWithoutNormalization => DeError(format!(
                        "key {:?} is not ASCII and the unicode-normalization feature is disabled",
                        raw
                    )),
                })?;
                let key: &str = normalized.as_deref().unwrap_or(raw);
                if !self.seen.insert(key.as_bytes().to_vec()) {
                    return Err(DeError(format!("keys equal after NFC normalization: {:?}", key)));
                }
                let key = match_name(key, fields, self.fields_need_normalizing);
                seed.deserialize(key.into_deserializer())
            }
        }
    }
}

impl<'de, 'a> de::MapAccess<'de> for KvMapAccess<'a, 'de> {
    type Error = DeError;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, DeError> {
        if self.done { return Ok(None); }
        let b = self.de.take_u8()?;
        if b == 0xFF {
            self.done = true;
            return Ok(None);
        }
        if Deserializer::base_type(b) != 0x80 {
            return Err(DeError(format!("Key-Value Array element must be a pair Object, got 0x{:02X}", b)));
        }
        // The pair Object is a nesting level (§7.2); `next_value_seed` leaves it.
        self.de.enter()?;
        match self.read_name()? {
            Some(b'k') => {
                let k = self.read_key(seed)?;
                self.expect_name(b'v')?;
                self.pending_value = None;
                Ok(Some(k))
            }
            Some(_) => {
                // `v` before `k`: keep the value's bytes for `next_value_seed`.
                let start = self.de.buf;
                self.de.skip_value()?;
                self.pending_value = Some(&start[..start.len() - self.de.buf.len()]);
                self.expect_name(b'k')?;
                Ok(Some(self.read_key(seed)?))
            }
            None => Err(DeError("Key-Value Array pair is missing \"k\" and \"v\"".to_string())),
        }
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, DeError> {
        let v = match self.pending_value.take() {
            Some(bytes) => {
                let mut sub = Deserializer {
                    buf: bytes,
                    depth: self.de.depth,
                    max_depth: self.de.max_depth,
                    at_root: false,
                    revision: None,
                };
                seed.deserialize(&mut sub)?
            }
            None => seed.deserialize(&mut *self.de)?,
        };
        if self.de.take_u8()? != 0x00 {
            return Err(DeError(
                "Key-Value Array pair must have exactly the keys \"k\" and \"v\"".to_string(),
            ));
        }
        self.de.leave();
        Ok(v)
    }
}

// ── Enum access ───────────────────────────────────────────────────────────────

struct EnumAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    variants: &'static [&'static str],
}

impl<'de, 'a> de::EnumAccess<'de> for EnumAccess<'a, 'de> {
    type Error = DeError;
    type Variant = VariantAccess<'a, 'de>;

    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, VariantAccess<'a, 'de>), DeError> {
        let klen = self.de.take_u8()? as usize;
        if klen == 0 {
            return Err(DeError("empty key in enum object".to_string()));
        }
        let (_, raw, normalized) = read_key(self.de, klen)?;
        let key = normalized.as_deref().unwrap_or(raw);
        let need_normalizing = self.variants.iter().any(|v| !v.is_ascii());
        let key = match_name(key, self.variants, need_normalizing);
        let v = seed.deserialize(key.into_deserializer())?;
        Ok((v, VariantAccess { de: self.de }))
    }
}

struct VariantAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
}

impl<'de, 'a> de::VariantAccess<'de> for VariantAccess<'a, 'de> {
    type Error = DeError;

    fn unit_variant(self) -> Result<(), DeError> {
        let b = self.de.take_u8()?;
        if b != 0x00 {
            return Err(DeError(format!("expected Null for unit variant, got 0x{:02X}", b)));
        }
        let term = self.de.take_u8()?;
        if term != 0x00 {
            return Err(DeError("expected object terminator after unit variant".to_string()));
        }
        Ok(())
    }

    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, DeError> {
        let v = seed.deserialize(&mut *self.de)?;
        let term = self.de.take_u8()?;
        if term != 0x00 {
            return Err(DeError("expected object terminator after newtype variant".to_string()));
        }
        Ok(v)
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        use de::Deserializer as _;
        let v = (&mut *self.de).deserialize_tuple(len, visitor)?;
        let term = self.de.take_u8()?;
        if term != 0x00 {
            return Err(DeError("expected object terminator after tuple variant".to_string()));
        }
        Ok(v)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        use de::Deserializer as _;
        let v = (&mut *self.de).deserialize_struct("", fields, visitor)?;
        let term = self.de.take_u8()?;
        if term != 0x00 {
            return Err(DeError("expected object terminator after struct variant".to_string()));
        }
        Ok(v)
    }
}
