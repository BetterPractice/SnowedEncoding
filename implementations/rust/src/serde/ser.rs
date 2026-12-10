use alloc::{collections::{BTreeMap, BTreeSet}, format, string::String, string::ToString, vec::Vec};
use core::fmt;

use serde::ser::{self, Serialize};

use crate::keys::{canonical_decimal, normalize_key, NormalizeError};
use crate::serde::{DATETIME_TOKEN, DECIMAL_TOKEN, UUID_TOKEN};
use crate::types::{layout, Layout, BINARY, DECIMAL, STRING, UUID};
use crate::{EncodeOptions, EncodingTarget};

// ── Error ─────────────────────────────────────────────────────────────────────

/// Serialization error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerError(String);

impl fmt::Display for SerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::error::Error for SerError {}

impl ser::Error for SerError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        SerError(format!("{}", msg))
    }
}

// ── Public entry point ────────────────────────────────────────────────────────

/// Encodes a `Serialize` value into Snowed binary bytes.
///
/// Structs are written as Objects (records) and every map (`serialize_map`:
/// `HashMap`, `BTreeMap`, and structs with `#[serde(flatten)]` fields) as a
/// Key-Value Array (0x41, §5.11.1), whatever its key type. Map keys are
/// written as ordinary values: a `String` key isn't normalized and has no
/// length limit, an integer key stays an integer. Two map keys equal by
/// Snowed type and value are an error.
///
/// Object keys (struct field names and enum variant keys) are
/// normalized to NFC, and two keys in one object that are equal after
/// normalization are an error (§6.1), as is writing the same key twice
/// (§5.12), for example from a custom `Serialize` impl. Decimal text written through
/// [`DECIMAL_TOKEN`] must be a finite decimal in plain notation and is
/// written in canonical form (§5.9). Arrays and Objects nested deeper than
/// [`crate::DEFAULT_MAX_DEPTH`] are an error (§7.2), so the output is always accepted by
/// [`from_bytes`](crate::serde::from_bytes); use [`Serializer::with_max_depth`]
/// to change the limit.
///
/// Writes for target 0.4 (§7.4): the output starts with the Document Header
/// `FE 01` (§7.3), and strings, bytes, decimals and UUIDs use the `varuint`
/// form (0x90–0x93). Use [`to_bytes_with_options`] to suppress the header
/// or to write for 0.3 parsers.
pub fn to_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, SerError> {
    to_bytes_with_options(value, &EncodeOptions::new())
}

/// Like [`to_bytes`], with caller-chosen [`EncodeOptions`]: the encoding
/// target, whether to write the Document Header, and the maximum nesting
/// depth.
///
/// ```
/// use snowed::{serde::to_bytes_with_options, EncodeOptions, EncodingTarget};
///
/// let legacy = EncodeOptions::new().target(EncodingTarget::V0_3);
/// assert_eq!(to_bytes_with_options("hi", &legacy).unwrap(), [0x11, 2, 0, 0, 0, 0, 0, 0, 0, b'h', b'i']);
///
/// let bare = EncodeOptions::new().write_header(false);
/// assert_eq!(to_bytes_with_options("hi", &bare).unwrap(), [0x91, 2, b'h', b'i']);
/// ```
pub fn to_bytes_with_options<T: Serialize + ?Sized>(value: &T, options: &EncodeOptions) -> Result<Vec<u8>, SerError> {
    let mut s = Serializer::with_options(*options);
    value.serialize(&mut s)?;
    Ok(s.into_bytes())
}

// ── Serializer ────────────────────────────────────────────────────────────────

/// A serde `Serializer` that writes Snowed binary data.
///
/// Each root value serialized into it gets its own Document Header when the
/// options call for one (§7.3, §7.1), so serializing several values into one
/// `Serializer` writes a stream that [`crate::decode_prefix`] or a series of
/// [`Deserializer`](crate::serde::Deserializer)s can read back.
pub struct Serializer {
    out: Vec<u8>,
    depth: usize,
    options: EncodeOptions,
    /// One entry per open Object, innermost last, recording its keys for
    /// duplicate and collision detection (§5.12, §6.1).
    objects: Vec<ObjectKeys>,
}

/// How many keys an Object tracks inline, compared by linear scan, before
/// switching to an index. Objects with this many keys or fewer, all left
/// unchanged by normalization, need no allocation.
const INLINE_KEYS: usize = 16;

/// The keys written so far in one Object.
#[derive(Default)]
struct ObjectKeys {
    /// Each key's normalized bytes as `(start, len)` in `out`, for the first
    /// `INLINE_KEYS` keys.
    inline: [(usize, usize); INLINE_KEYS],
    inline_len: usize,
    /// Every key's normalized bytes → its start in `out`, once there are
    /// more than `INLINE_KEYS` keys.
    index: Option<BTreeMap<Vec<u8>, usize>>,
    /// The raw text of each key that normalization changed, by its start in
    /// `out`. Any other key's raw text is its normalized bytes.
    raw_of_changed: Vec<(usize, String)>,
}

impl ObjectKeys {
    /// The start in `out` of an earlier key whose normalized bytes are `kb`.
    fn find(&self, out: &[u8], kb: &[u8]) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(kb).copied(),
            None => self.inline[..self.inline_len]
                .iter()
                .find(|&&(start, len)| &out[start..start + len] == kb)
                .map(|&(start, _)| start),
        }
    }

    /// The raw text of the key written at `start`, whose normalized bytes are `normalized`.
    fn raw<'a>(&'a self, start: usize, normalized: &'a [u8]) -> &'a [u8] {
        self.raw_of_changed
            .iter()
            .find(|(s, _)| *s == start)
            .map_or(normalized, |(_, raw)| raw.as_bytes())
    }

    fn insert(&mut self, out: &[u8], start: usize, len: usize) {
        if let Some(index) = &mut self.index {
            index.insert(out[start..start + len].to_vec(), start);
        } else if self.inline_len < INLINE_KEYS {
            self.inline[self.inline_len] = (start, len);
            self.inline_len += 1;
        } else {
            let mut index: BTreeMap<Vec<u8>, usize> = self.inline
                .iter()
                .map(|&(s, l)| (out[s..s + l].to_vec(), s))
                .collect();
            index.insert(out[start..start + len].to_vec(), start);
            self.index = Some(index);
        }
    }
}

impl Default for Serializer {
    fn default() -> Self { Self::new() }
}

impl Serializer {
    /// Creates a serializer with the default [`EncodeOptions`]: target 0.4,
    /// with a Document Header, depth limit [`crate::DEFAULT_MAX_DEPTH`].
    pub fn new() -> Self {
        Self::with_options(EncodeOptions::new())
    }

    /// Creates a serializer that rejects Arrays and Objects nested deeper
    /// than `max_depth` (the root container is depth 1; §7.2), with the
    /// other options at their defaults.
    pub fn with_max_depth(max_depth: usize) -> Self {
        Self::with_options(EncodeOptions::new().max_depth(max_depth))
    }

    /// Creates a serializer with the given options: encoding target (§7.4),
    /// Document Header (§7.3) and maximum depth (§7.2).
    pub fn with_options(options: EncodeOptions) -> Self {
        Self { out: Vec::new(), depth: 0, options, objects: Vec::new() }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.out
    }

    fn push(&mut self, b: u8) { self.out.push(b); }

    /// Writes a value's type byte. At depth 0 this starts a root value, so
    /// it first writes the Document Header, if the options call for one.
    /// Every value goes through here, so the header can't appear anywhere
    /// but before a root value.
    fn push_type(&mut self, b: u8) {
        if self.depth == 0 {
            self.options.write_header_to(&mut self.out);
        }
        self.out.push(b);
    }

    fn target(&self) -> EncodingTarget { self.options.target }

    /// Writes a container's type byte one level deeper, failing past
    /// `max_depth`. Every call is paired with a `close`.
    fn open(&mut self, type_byte: u8) -> Result<(), SerError> {
        let max_depth = self.options.max_depth;
        if self.depth >= max_depth {
            return Err(SerError(format!("nesting depth exceeds maximum of {}", max_depth)));
        }
        self.push_type(type_byte);
        self.depth += 1;
        if type_byte == 0x80 {
            self.objects.push(ObjectKeys::default());
        }
        Ok(())
    }

    /// Writes a container's terminator and leaves its level.
    fn close(&mut self, terminator: u8) {
        self.depth -= 1;
        self.push(terminator);
        if terminator == 0x00 {
            self.objects.pop();
        }
    }

    fn push_le64(&mut self, v: u64) { self.out.extend_from_slice(&v.to_le_bytes()); }

    /// Writes a Binary-family value in the target's form: `subtype` is the
    /// fixed-length type byte (0x10–0x13).
    fn write_binary(&mut self, subtype: u8, bytes: &[u8]) {
        let target = self.target();
        if self.depth == 0 {
            self.options.write_header_to(&mut self.out);
        }
        target.write_binary(subtype, bytes, &mut self.out);
    }

    /// Serializes `value` into a separate buffer with this serializer's
    /// target and no header, for the special-type tokens to inspect.
    fn serialize_to_buf<T: Serialize + ?Sized>(&self, value: &T) -> Result<Vec<u8>, SerError> {
        let mut s = Serializer::with_options(self.options.write_header(false));
        value.serialize(&mut s)?;
        Ok(s.out)
    }

    /// Writes an Object key: normalized to NFC, then checked for length
    /// (1–255 bytes), for repeating an earlier key in the same Object
    /// (§5.12: encoders should not write duplicate keys), and for colliding
    /// with one after normalization (§6.1).
    fn write_key(&mut self, key: &str) -> Result<(), SerError> {
        let normalized = normalize_key(key).map_err(|e| match e {
            NormalizeError::NonAsciiWithoutNormalization => SerError(format!(
                "key {:?} is not ASCII and the unicode-normalization feature is disabled",
                key
            )),
        })?;
        let changed = normalized.is_some();
        let kb = normalized.as_deref().unwrap_or(key).as_bytes();
        if kb.is_empty() {
            // A 0x00 length byte is the object terminator (§6).
            return Err(SerError("object key must not be empty".to_string()));
        }
        if kb.len() > 255 {
            return Err(SerError(format!("key {:?} exceeds 255 bytes", key)));
        }
        if let Some(frame) = self.objects.last() {
            if let Some(start) = frame.find(&self.out, kb) {
                let shown = core::str::from_utf8(kb).unwrap_or_default();
                return Err(SerError(if frame.raw(start, kb) == key.as_bytes() {
                    format!("duplicate object key {:?}", shown)
                } else {
                    format!("keys collide after NFC normalization: {:?}", shown)
                }));
            }
        }
        let len = kb.len();
        self.push(len as u8);
        let start = self.out.len();
        self.out.extend_from_slice(kb);
        if let Some(frame) = self.objects.last_mut() {
            frame.insert(&self.out, start, len);
            if changed {
                frame.raw_of_changed.push((start, key.to_string()));
            }
        }
        Ok(())
    }
}

// ── Inspect a separately serialized value ─────────────────────────────────────

/// If `buf` is exactly one Binary-family value, in either form, returns its
/// fixed-length subtype byte and payload.
fn binary_payload(buf: &[u8]) -> Option<(u8, &[u8])> {
    let (&b, rest) = buf.split_first()?;
    let Layout::Binary { subtype, varuint } = layout(b) else { return None };
    let (len, used) = if varuint {
        crate::varuint::read(rest).ok()?
    } else {
        (u64::from_le_bytes(rest.get(..8)?.try_into().ok()?), 8)
    };
    let payload = &rest[used..];
    (payload.len() as u64 == len).then_some((subtype, payload))
}

// ── Main Serializer trait impl ────────────────────────────────────────────────

impl<'a> ser::Serializer for &'a mut Serializer {
    type Ok = ();
    type Error = SerError;

    // Use Self for seq/map/struct — the serializer is its own compound accumulator.
    type SerializeSeq           = Self;
    type SerializeTuple         = Self;
    type SerializeTupleStruct   = Self;
    type SerializeTupleVariant  = Self;
    type SerializeMap           = MapState<'a>;
    type SerializeStruct        = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> Result<(), SerError> {
        self.push_type(if v { 0x03 } else { 0x02 });
        Ok(())
    }

    fn serialize_i8(self, v: i8)   -> Result<(), SerError> { self.serialize_i64(v as i64) }
    fn serialize_i16(self, v: i16) -> Result<(), SerError> { self.serialize_i64(v as i64) }
    fn serialize_i32(self, v: i32) -> Result<(), SerError> { self.serialize_i64(v as i64) }
    fn serialize_i64(self, v: i64) -> Result<(), SerError> {
        self.push_type(0x04);
        self.push_le64(v as u64);
        Ok(())
    }

    fn serialize_u8(self, v: u8)   -> Result<(), SerError> { self.serialize_u64(v as u64) }
    fn serialize_u16(self, v: u16) -> Result<(), SerError> { self.serialize_u64(v as u64) }
    fn serialize_u32(self, v: u32) -> Result<(), SerError> { self.serialize_u64(v as u64) }
    fn serialize_u64(self, v: u64) -> Result<(), SerError> {
        self.push_type(0x05);
        self.push_le64(v);
        Ok(())
    }

    fn serialize_f32(self, v: f32) -> Result<(), SerError> { self.serialize_f64(v as f64) }
    fn serialize_f64(self, v: f64) -> Result<(), SerError> {
        self.push_type(0x08);
        self.push_le64(v.to_bits());
        Ok(())
    }

    fn serialize_char(self, v: char) -> Result<(), SerError> {
        let mut buf = [0u8; 4];
        let s = v.encode_utf8(&mut buf);
        self.serialize_str(s)
    }

    fn serialize_str(self, v: &str) -> Result<(), SerError> {
        self.write_binary(STRING, v.as_bytes());
        Ok(())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), SerError> {
        self.write_binary(BINARY, v);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), SerError> { self.push_type(0x00); Ok(()) }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), SerError> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), SerError> { self.push_type(0x00); Ok(()) }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), SerError> {
        self.push_type(0x00);
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<(), SerError> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<(), SerError> {
        match name {
            UUID_TOKEN => {
                // The inner value must be 16 bytes, written as Binary.
                let buf = self.serialize_to_buf(value)?;
                match binary_payload(&buf) {
                    Some((BINARY, payload)) if payload.len() == 16 => {
                        self.write_binary(UUID, payload);
                        Ok(())
                    }
                    _ => Err(SerError("UUID_TOKEN: inner value must serialize as 16-byte &[u8]".to_string())),
                }
            }
            DATETIME_TOKEN => {
                let buf = self.serialize_to_buf(value)?;
                // Expected: 0x08 <8 bytes>
                if buf.len() == 9 && buf[0] == 0x08 {
                    self.push_type(0x09);
                    self.out.extend_from_slice(&buf[1..]);
                    return Ok(());
                }
                Err(SerError("DATETIME_TOKEN: inner value must serialize as f64".to_string()))
            }
            DECIMAL_TOKEN => {
                // The inner value must be decimal text, written as a String.
                let buf = self.serialize_to_buf(value)?;
                let Some((STRING, payload)) = binary_payload(&buf) else {
                    return Err(SerError("DECIMAL_TOKEN: inner value must serialize as &str".to_string()));
                };
                let text = core::str::from_utf8(payload)
                    .map_err(|_| SerError("DECIMAL_TOKEN: text is not valid UTF-8".to_string()))?;
                // Only finite decimals in plain notation (§5.9).
                let canonical =
                    canonical_decimal(text).ok_or_else(|| SerError(format!("invalid decimal {:?}", text)))?;
                self.write_binary(DECIMAL, canonical.as_bytes());
                Ok(())
            }
            _ => value.serialize(self),
        }
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), SerError> {
        self.open(0x80)?;
        self.write_key(variant)?;
        value.serialize(&mut *self)?;
        self.close(0x00);
        Ok(())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self, SerError> {
        self.open(0x40)?;
        Ok(self)
    }

    fn serialize_tuple(self, len: usize) -> Result<Self, SerError> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Self, SerError> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self, SerError> {
        // Encode as { variant: [ ... ] }; SerializeTupleVariant::end closes both.
        self.open(0x80)?;
        self.write_key(variant)?;
        self.open(0x40)?;
        Ok(self)
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<MapState<'a>, SerError> {
        self.open(0x41)?;
        Ok(MapState { ser: self, seen: BTreeSet::new(), in_pair: false })
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Self, SerError> {
        self.open(0x80)?;
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self, SerError> {
        // Encode as { variant: { ... } }; SerializeStructVariant::end closes both.
        self.open(0x80)?;
        self.write_key(variant)?;
        self.open(0x80)?;
        Ok(self)
    }

    fn collect_str<T: fmt::Display + ?Sized>(self, value: &T) -> Result<(), SerError> {
        let s = format!("{}", value);
        self.serialize_str(&s)
    }
}

// ── SerializeSeq / Tuple / TupleStruct (all use `Self`) ───────────────────────

impl ser::SerializeSeq for &mut Serializer {
    type Ok = ();
    type Error = SerError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerError> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), SerError> {
        self.close(0xFF); // sentinel
        Ok(())
    }
}

impl ser::SerializeTuple for &mut Serializer {
    type Ok = ();
    type Error = SerError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<(), SerError> { ser::SerializeSeq::end(self) }
}

impl ser::SerializeTupleStruct for &mut Serializer {
    type Ok = ();
    type Error = SerError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<(), SerError> { ser::SerializeSeq::end(self) }
}

impl ser::SerializeTupleVariant for &mut Serializer {
    type Ok = ();
    type Error = SerError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<(), SerError> {
        self.close(0xFF); // inner array
        self.close(0x00); // outer { variant: ... } object
        Ok(())
    }
}

// ── SerializeStruct / StructVariant (use `Self`) ──────────────────────────────

impl ser::SerializeStruct for &mut Serializer {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SerError> {
        self.write_key(key)?;
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), SerError> {
        self.close(0x00);
        Ok(())
    }
}

impl ser::SerializeStructVariant for &mut Serializer {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SerError> {
        ser::SerializeStruct::serialize_field(self, key, value)
    }

    fn end(self) -> Result<(), SerError> {
        self.close(0x00); // inner struct object
        self.close(0x00); // outer { variant: ... } object
        Ok(())
    }
}

// ── Map serializer ────────────────────────────────────────────────────────────

/// State for serializing a map as a Key-Value Array (§5.11.1): each entry
/// is a pair Object `{k: key, v: value}`.
pub struct MapState<'a> {
    ser: &'a mut Serializer,
    /// Canonical encodings of the keys written so far, for duplicate
    /// detection: equal keys by Snowed type and value are an error.
    seen: BTreeSet<Vec<u8>>,
    /// Whether a pair Object is open, awaiting its value.
    in_pair: bool,
}

/// The canonical encoding of the map key whose serde encoding is `bytes`
/// (§5.11.1). Scalars other than Decimal are canonical as written (every
/// key in one map is written with the same target, so in the same form);
/// any other key is decoded and re-encoded (sorting and normalizing Object
/// keys, canonicalizing Decimals).
fn canonical_key_bytes(bytes: &[u8]) -> Result<Vec<u8>, SerError> {
    let scalar = |b: u8| match layout(b) {
        Layout::Null | Layout::Int | Layout::Float => true,
        Layout::Binary { subtype, .. } => subtype != DECIMAL,
        _ => false,
    };
    match bytes.first() {
        Some(&b) if scalar(b) => Ok(bytes.to_vec()),
        _ => {
            let value = crate::decode_with_max_depth(bytes, usize::MAX)
                .map_err(|e| SerError(format!("map key is not a valid Snowed value: {:?}", e)))?;
            crate::encode::canonical_key(&value)
                .map_err(|e| SerError(format!("map key can't be encoded: {:?}", e)))
        }
    }
}

impl ser::SerializeMap for MapState<'_> {
    type Ok = ();
    type Error = SerError;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), SerError> {
        if self.in_pair {
            return Err(SerError("serialize_key called twice without serialize_value".to_string()));
        }
        // The pair Object is one nesting level below the Key-Value Array (§7.2).
        self.ser.open(0x80)?;
        self.in_pair = true;
        self.ser.write_key("k")?;
        let start = self.ser.out.len();
        key.serialize(&mut *self.ser)?;
        let canonical = canonical_key_bytes(&self.ser.out[start..])?;
        if !self.seen.insert(canonical) {
            return Err(SerError("duplicate map key".to_string()));
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerError> {
        if !self.in_pair {
            return Err(SerError("serialize_value called without serialize_key".to_string()));
        }
        self.ser.write_key("v")?;
        value.serialize(&mut *self.ser)?;
        self.ser.close(0x00);
        self.in_pair = false;
        Ok(())
    }

    fn end(self) -> Result<(), SerError> {
        if self.in_pair {
            return Err(SerError("map ended after a key without a value".to_string()));
        }
        self.ser.close(0xFF);
        Ok(())
    }
}
