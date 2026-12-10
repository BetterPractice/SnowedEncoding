use alloc::{collections::BTreeSet, format, string::String, string::ToString, vec::Vec};
use core::fmt;

use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};

use crate::keys::{normalize_key, NormalizeError};
use crate::serde::{DATETIME_TOKEN, DECIMAL_TOKEN, UUID_TOKEN};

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
pub struct Deserializer<'de> {
    pub(crate) buf: &'de [u8],
    depth: usize,
    max_depth: usize,
}

impl<'de> Deserializer<'de> {
    pub fn new(buf: &'de [u8]) -> Self {
        Self::with_max_depth(buf, crate::DEFAULT_MAX_DEPTH)
    }

    /// Creates a deserializer that rejects Arrays and Objects nested deeper
    /// than `max_depth` (the root container is depth 1; §7.2).
    pub fn with_max_depth(buf: &'de [u8], max_depth: usize) -> Self {
        Self { buf, depth: 0, max_depth }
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

    fn take_decimal(&mut self) -> Result<&'de str, DeError> {
        let s = self.take_str()?;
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

    /// Reads a byte in value-type position, rejecting the reserved range
    /// 0x90–0xFE (§4.5). Key lengths and terminators use `take_u8`.
    fn take_type(&mut self) -> Result<u8, DeError> {
        let b = self.take_u8()?;
        if crate::decode::is_reserved_type(b) {
            return Err(reserved_type_error(b));
        }
        Ok(b)
    }

    fn take_le64(&mut self) -> Result<u64, DeError> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
    }

    /// Reads a Binary-family length (`varuint`, §3.3), rejecting
    /// non-minimal, overflowing and truncated encodings.
    fn take_varuint(&mut self) -> Result<u64, DeError> {
        use crate::varuint::VarUintError;
        let (value, used) = crate::varuint::read(self.buf).map_err(|e| {
            DeError(
                match e {
                    VarUintError::Truncated => "unexpected EOF",
                    VarUintError::NonMinimal => "non-minimal varuint length",
                    VarUintError::Overflow => "varuint length overflows u64",
                }
                .to_string(),
            )
        })?;
        self.buf = &self.buf[used..];
        Ok(value)
    }

    fn take_bytes(&mut self) -> Result<&'de [u8], DeError> {
        let len = self.take_varuint()?;
        let len = usize::try_from(len)
            .map_err(|_| DeError("length overflow".to_string()))?;
        self.take(len)
    }

    fn take_str(&mut self) -> Result<&'de str, DeError> {
        let bytes = self.take_bytes()?;
        core::str::from_utf8(bytes).map_err(|_| DeError("invalid UTF-8".to_string()))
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
        let b = self.take_type()?;
        if b == 0x41 {
            return self.nested(|de| visitor.visit_map(KvMapAccess::new(de, Some(fields))));
        }
        if Deserializer::base_type(b) != 0x80 {
            return Err(DeError(format!("expected Object or Key-Value Array, got 0x{:02X}", b)));
        }
        self.nested(|de| visitor.visit_map(MapAccess::new(de, fields)))
    }

    /// Compute the base type for a given type byte (forward-compat rule,
    /// §4.4). A reserved byte (0x90–0xFE, §4.5) has no base type and maps to
    /// [`RESERVED`], which no caller accepts; `take_type` rejects it first.
    fn base_type(b: u8) -> u8 {
        match b {
            0x00        => 0x00,
            0x01        => 0x00, // reserved → Null
            0x02..=0x07 => 0x04, // Int64 subtypes
            0x08..=0x0F => 0x08, // Float64 subtypes
            0x10..=0x3F => 0x10, // Binary subtypes
            0x40..=0x7F => 0x40, // Array subtypes
            0x80..=0x8F => 0x80, // Object subtypes
            0x90..=0xFE => RESERVED, // reserved (§4.5): never rounded down
            0xFF        => 0xFF,
        }
    }

    /// Read and discard one complete value (used in deserialize_ignored_any).
    fn skip_value(&mut self) -> Result<(), DeError> {
        let b = self.take_type()?;
        match Self::base_type(b) {
            0x00 => Ok(()),
            0x04 => { self.take(8)?; Ok(()) }
            0x08 => { self.take(8)?; Ok(()) }
            0x10 => { self.take_bytes()?; Ok(()) }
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
            _ => Err(DeError(format!("unexpected byte 0x{:02X} while skipping", b))),
        }
    }
}

// ── Deserializer trait impl ───────────────────────────────────────────────────

impl<'de> de::Deserializer<'de> for &mut Deserializer<'de> {
    type Error = DeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        let b = self.take_type()?;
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
            0x10 => match b {
                0x11 => { let s = self.take_str()?; visitor.visit_borrowed_str(s) }
                0x12 => { let s = self.take_decimal()?; visitor.visit_borrowed_str(s) }
                0x13 => { let bs = self.take_bytes()?; visitor.visit_borrowed_bytes(bs) }
                _    => { let bs = self.take_bytes()?; visitor.visit_borrowed_bytes(bs) }
            },
            0x40 if b == 0x41 => self.nested(|de| visitor.visit_map(KvMapAccess::new(de, None))),
            0x40 => self.nested(|de| visitor.visit_seq(SeqAccess { de, done: false })),
            0x80 => self.nested(|de| visitor.visit_map(MapAccess::new(de, &[]))),
            _    => Err(DeError(format!("unexpected type byte 0x{:02X}", b))),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.take_type()? {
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
        let b = self.take_type()?;
        if Deserializer::base_type(b) != 0x10 {
            return Err(DeError(format!("expected Binary-family, got 0x{:02X}", b)));
        }
        visitor.visit_borrowed_bytes(self.take_bytes()?)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        if self.peek()? == 0x00 {
            self.take_u8()?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        let b = self.take_type()?;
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
        match name {
            UUID_TOKEN => {
                let b = self.take_type()?;
                if b != 0x13 {
                    return Err(DeError(format!("expected UUID (0x13), got 0x{:02X}", b)));
                }
                let len = self.take_varuint()?;
                if len != 16 {
                    return Err(DeError(format!("UUID must be 16 bytes, got {}", len)));
                }
                let bytes = self.take(16)?;
                visitor.visit_borrowed_bytes(bytes)
            }
            DATETIME_TOKEN => {
                let b = self.take_type()?;
                if b != 0x09 {
                    return Err(DeError(format!("expected DateTime (0x09), got 0x{:02X}", b)));
                }
                visitor.visit_f64(f64::from_bits(self.take_le64()?))
            }
            DECIMAL_TOKEN => {
                let b = self.take_type()?;
                if b != 0x12 {
                    return Err(DeError(format!("expected Decimal (0x12), got 0x{:02X}", b)));
                }
                visitor.visit_borrowed_str(self.take_decimal()?)
            }
            _ => visitor.visit_newtype_struct(self),
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        let b = self.take_type()?;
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
        if self.peek()? == 0x41 {
            self.take_u8()?;
            return self.nested(|de| visitor.visit_map(KvMapAccess::new(de, None)));
        }
        let b = self.take_type()?;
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
        let peeked = self.peek()?;
        if crate::decode::is_reserved_type(peeked) {
            return Err(reserved_type_error(peeked));
        }
        if peeked == 0x11 {
            self.take_u8()?;
            let s = self.take_str()?;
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
        self.skip_value()?;
        visitor.visit_unit()
    }
}

// ── Free helpers ──────────────────────────────────────────────────────────────

/// What [`Deserializer::base_type`] returns for a reserved type byte.
const RESERVED: u8 = 0x90;

fn reserved_type_error(b: u8) -> DeError {
    DeError(format!("reserved type byte 0x{:02X} (§4.5)", b))
}

fn read_int64<'de>(de: &mut Deserializer<'de>) -> Result<i64, DeError> {
    let b = de.take_type()?;
    match b {
        0x02 => Ok(0),
        0x03 => Ok(1),
        b if Deserializer::base_type(b) == 0x04 => Ok(de.take_le64()? as i64),
        _ => Err(DeError(format!("expected Int64/Bool, got 0x{:02X}", b))),
    }
}

fn read_uint64<'de>(de: &mut Deserializer<'de>) -> Result<u64, DeError> {
    let b = de.take_type()?;
    match Deserializer::base_type(b) {
        0x04 => Ok(de.take_le64()?),
        _ => Err(DeError(format!("expected UInt64/Int64, got 0x{:02X}", b))),
    }
}

fn read_float64<'de>(de: &mut Deserializer<'de>) -> Result<f64, DeError> {
    let b = de.take_type()?;
    if Deserializer::base_type(b) != 0x08 {
        return Err(DeError(format!("expected Float64, got 0x{:02X}", b)));
    }
    Ok(f64::from_bits(de.take_le64()?))
}

fn read_str<'de>(de: &mut Deserializer<'de>) -> Result<&'de str, DeError> {
    let b = de.take_type()?;
    if Deserializer::base_type(b) != 0x10 {
        return Err(DeError(format!("expected String/Binary, got 0x{:02X}", b)));
    }
    de.take_str()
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
                let b = self.de.take_type()?;
                if b != 0x11 {
                    return Err(DeError(format!(
                        "a record read from a Key-Value Array needs String keys, got type 0x{:02X}",
                        b
                    )));
                }
                let raw = self.de.take_str()?;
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
        let b = self.de.take_type()?;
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
                let mut sub = Deserializer { buf: bytes, depth: self.de.depth, max_depth: self.de.max_depth };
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
        let b = self.de.take_type()?;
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
