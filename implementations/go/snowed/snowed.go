// Package snowed implements the Snowed binary serialization format.
//
// # Encoding
//
// Use [Marshal] to encode a Go value to Snowed bytes, or [NewEncoder] to write
// directly to an [io.Writer].
//
//	data, err := snowed.Marshal(myStruct)
//
// # Decoding
//
// Use [Unmarshal] to decode Snowed bytes into a Go value, or [NewDecoder] to
// read from an [io.Reader].
//
//	var out MyStruct
//	err := snowed.Unmarshal(data, &out)
//
// # Struct tags
//
// Struct fields are mapped to Snowed object keys using the `snowed` tag:
//
//	type Record struct {
//	    ID     string    `snowed:"id,uuid"`        // encode/decode as UUID (0x13)
//	    Amount string    `snowed:"amount,decimal"` // encode/decode as Decimal (0x12)
//	    Name   string    `snowed:"name"`           // encode/decode as String (0x11)
//	    Note   string    `snowed:"note,omitempty"` // omit if empty string
//	    Hidden string    `snowed:"-"`              // always skip
//	}
//
// # Type mapping
//
//	Go type          → Snowed type
//	bool             → Bool (0x02/0x03)
//	int*             → Int64 (0x04)
//	uint*            → UInt64 (0x05)
//	float32/float64  → Float64 (0x08)
//	time.Time        → DateTime (0x09) — always UTC
//	[]byte           → Binary (0x10)
//	string           → String (0x11)
//	string + decimal → Decimal (0x12)
//	snowed.UUID      → UUID (0x13)
//	string + uuid    → UUID (0x13)
//	slice/array      → Array (0x40)
//	map[K]V          → Key-Value Array (0x41)
//	struct           → Object (0x80)
//	nil pointer/map  → Null (0x00)
//
// # Maps and records
//
// A struct is a record: it is written as an Object (0x80) whose keys are its
// field names. A map is written as a Key-Value Array (0x41, §5.11.1), with any
// key type the encoder supports, string keys included. Map keys are ordinary
// values: an int key stays Int64, and a string key is a String value that is
// not normalized and has no length limit. Pairs are sorted by their encoded
// key bytes, so output is deterministic. Two keys that encode to the same
// value (int(1) and int64(1) in a map[any]V) are an encode error.
//
// Decoding is lenient between the forms. A map accepts a Key-Value Array,
// decoding each key as the map's key type, or an Object, whose keys decode as
// String values (an empty Object is an empty map of any key type). A key the
// map already holds by Go equality, such as Float64 0.0 after -0.0, is a
// decode error. A struct accepts an Object, or a Key-Value Array whose keys
// are all Strings; those keys are normalized to NFC and matched to field
// names, and two keys equal after normalization, or a non-String key, are a
// decode error.
//
// A [Value] keeps a Key-Value Array as [TypeKeyValueArray] with its pairs in
// wire order ([Value].Pairs), so re-encoding writes the same pairs again.
// Two pairs with equal keys, compared by Snowed type and value, are an error
// on both decode and encode.
//
// # Object keys
//
// Struct field names and [Value] object keys are converted to Unicode Normalization
// Form C (NFC) before they're written, and decoded keys are converted to NFC
// before they're stored or matched against field names (§6.1). The 1–255 byte
// key limit applies to the normalized form. Two keys in one object that are
// equal after normalization but differ in their bytes (for example "é" as
// U+00E9 and as "e" + U+0301) are an encode or decode error. Keys whose bytes
// are identical are duplicates: on decode the last occurrence wins.
// Pure-ASCII keys skip normalization.
//
// # Decimals
//
// Decimals are carried as strings (a `decimal`-tagged string field, or
// [Value].Decimal). On encode the text must be a finite number in plain
// notation (an optional '-', digits, and optionally '.' and digits); text
// such as "NaN", "Infinity", "1e5" or "abc" is an encode error. The value is
// written in canonical form, so "01.50" is written as "1.5" and "-0" as "0".
// Strings hold any precision, so decoding never rounds.
//
// # Dependencies
//
// The package depends only on the standard library and
// golang.org/x/text/unicode/norm, the Go project's Unicode normalization
// package, which the spec sanctions for NFC key normalization (§8).
package snowed

import (
	"bytes"
	"io"
	"reflect"
)

// Marshaler is the interface implemented by types that can encode themselves
// into Snowed binary format. The returned bytes must be exactly one complete,
// valid Snowed value, written as this package would write it: keys in NFC
// with no duplicates, and canonical decimals. The encoder checks this, and
// that the value fits in the remaining nesting depth, and returns an error
// otherwise. The bytes are written as returned, never rewritten.
type Marshaler interface {
	MarshalSnowed() ([]byte, error)
}

// Unmarshaler is the interface implemented by types that can decode themselves
// from Snowed binary format.
type Unmarshaler interface {
	UnmarshalSnowed([]byte) error
}

// Marshal encodes v into Snowed binary format and returns the bytes.
// Arrays and Objects nested deeper than [DefaultMaxDepth] are an error; use an
// [Encoder] with [Encoder.SetMaxDepth] to change the limit.
func Marshal(v any) ([]byte, error) {
	var buf bytes.Buffer
	enc := NewEncoder(&buf)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

// Unmarshal decodes Snowed binary data into v, which must be a non-nil pointer.
// Trailing bytes after the root value are rejected.
func Unmarshal(data []byte, v any) error {
	dec := NewDecoder(bytes.NewReader(data))
	if err := dec.Decode(v); err != nil {
		return err
	}
	// Ensure no trailing bytes remain.
	var probe [1]byte
	if n, _ := dec.r.Read(probe[:]); n > 0 {
		return &unmarshalError{"trailing bytes after root value"}
	}
	return nil
}

// Encoder writes Snowed-encoded values to an output stream.
type Encoder struct {
	w        io.Writer
	maxDepth int
}

// NewEncoder returns a new Encoder that writes to w.
func NewEncoder(w io.Writer) *Encoder { return &Encoder{w: w, maxDepth: DefaultMaxDepth} }

// SetMaxDepth sets the maximum nesting depth of Arrays and Objects (§7.2).
// The root container counts as depth 1; scalars don't count. The default is
// DefaultMaxDepth (64), the same as [Decoder], so an Encoder never writes a
// document that a default Decoder rejects. Encoding a value nested deeper
// returns an error.
func (e *Encoder) SetMaxDepth(n int) { e.maxDepth = n }

// Encode encodes v and writes the Snowed encoding to the stream.
func (e *Encoder) Encode(v any) error {
	st := &encodeState{Writer: e.w, maxDepth: e.maxDepth}
	// snowed.Value goes through the value path directly.
	if sv, ok := v.(Value); ok {
		return encodeValue(st, sv)
	}
	return encodeReflect(st, reflect.ValueOf(v))
}

// Decoder reads and decodes Snowed-encoded values from an input stream.
type Decoder struct {
	r        io.Reader
	maxDepth int
}

// NewDecoder returns a new Decoder that reads from r.
func NewDecoder(r io.Reader) *Decoder { return &Decoder{r: r, maxDepth: DefaultMaxDepth} }

// SetMaxDepth sets the maximum nesting depth of Arrays and Objects (§7.2).
// The root container counts as depth 1; scalars don't count. The default is
// DefaultMaxDepth (64).
func (d *Decoder) SetMaxDepth(n int) { d.maxDepth = n }

// Decode reads one Snowed-encoded value from the stream and stores the result
// in v, which must be a non-nil pointer.
func (d *Decoder) Decode(v any) error {
	// Buffer the entire remaining input so we can use the slice-based reader.
	// This matches the approach of encoding/json and keeps the decoder simple.
	data, err := io.ReadAll(d.r)
	if err != nil {
		return err
	}
	// Wrap unread bytes back so the caller can detect trailing data.
	r := newReader(data)
	r.maxDepth = d.maxDepth

	if sv, ok := v.(*Value); ok {
		val, err := decodeValue(r)
		if err != nil {
			return err
		}
		*sv = val
		// Wrap remaining bytes back into d.r.
		d.r = bytes.NewReader(data[r.pos:])
		return nil
	}

	rv := reflect.ValueOf(v)
	if rv.Kind() != reflect.Ptr || rv.IsNil() {
		return &unmarshalError{"Decode requires a non-nil pointer"}
	}
	if err := decodeInto(r, rv.Elem()); err != nil {
		return err
	}
	d.r = bytes.NewReader(data[r.pos:])
	return nil
}
