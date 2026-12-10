// Package snowed implements the Snowed binary serialization format.
//
// # Encoding
//
// Use [Marshal] to encode a Go value to Snowed bytes, or [NewEncoder] to write
// directly to an [io.Writer].
//
//	data, err := snowed.Marshal(myStruct)
//
// # Encoding targets and the Document Header
//
// An Encoder writes format 0.4 by default ([TargetV04]): each document starts
// with a Document Header, 0xFE and the revision as a varuint (0xFE 0x01),
// and Binary, String, Decimal and UUID are written as 0x90–0x93 with a
// varuint length (§5.7, §7.3). [Encoder.SetSuppressHeader] leaves the header
// out. [TargetV03] writes for readers that only know format 0.3: the
// fixed-length form, 0x10–0x13 with an 8-byte little-endian length, and
// never a header (§5.7.1, §7.4). Parsers for 0.3 misread 0.4 data, so keep
// writing 0.3 until every reader is upgraded.
//
//	var buf bytes.Buffer
//	enc := snowed.NewEncoder(&buf)
//	if err := enc.SetTarget(snowed.TargetV03); err != nil { // or ParseTarget("0.3")
//	    return err
//	}
//	err := enc.Encode(myStruct) // no header, 0x10–0x13
//
//	enc = snowed.NewEncoder(&buf)
//	enc.SetSuppressHeader(true)
//	err = enc.Encode(myStruct) // 0.4 without the FE 01 header
//
// Each call to [Encoder.Encode] writes one document with its own header.
// Nothing else writes a header: nested values never get one, and a
// [Marshaler]'s output must not start with one.
//
// # Decoding
//
// Use [Unmarshal] to decode Snowed bytes into a Go value, or [NewDecoder] to
// read from an [io.Reader].
//
//	var out MyStruct
//	err := snowed.Unmarshal(data, &out)
//
// Decoders accept both Binary-family forms, fixed-length (0x10–0x3F) and
// varuint (0x90–0xAF), in any mix, and decode them identically. A document
// may start with a Document Header; its revision never changes how the
// document is parsed, and [Decoder.HeaderRevision] reports it. 0xFE anywhere
// else a value is expected is an error, as is a header with no value after
// it.
//
// Unknown type bytes below 0xB0 round down to their base type (§4.4): for
// example 0x14 is read as fixed-length Binary, 0x95 as Binary, 0x81 as
// Object. Vector (0x94) is a draft and isn't implemented; it is read as
// Binary. The reserved bytes 0xB0–0xDF and 0xF0–0xFD and the Vector element
// types 0xE0–0xEF are an error wherever a value is expected (§4.5), including
// in a struct field the decoder would otherwise skip. In an Object's key
// length position every byte is a length, so keys of 144–255 bytes are fine.
//
// # Struct tags
//
// Struct fields are mapped to Snowed object keys using the `snowed` tag:
//
//	type Record struct {
//	    ID     string    `snowed:"id,uuid"`        // encode/decode as UUID (0x93)
//	    Amount string    `snowed:"amount,decimal"` // encode/decode as Decimal (0x92)
//	    Name   string    `snowed:"name"`           // encode/decode as String (0x91)
//	    Note   string    `snowed:"note,omitempty"` // omit if empty string
//	    Hidden string    `snowed:"-"`              // always skip
//	}
//
// # Type mapping
//
// Binary-family bytes are those of target 0.4; target 0.3 writes 0x10–0x13.
//
//	Go type          → Snowed type
//	bool             → Bool (0x02/0x03)
//	int*             → Int64 (0x04)
//	uint*            → UInt64 (0x05)
//	float32/float64  → Float64 (0x08)
//	time.Time        → DateTime (0x09) — always UTC
//	[]byte           → Binary (0x90)
//	string           → String (0x91)
//	string + decimal → Decimal (0x92)
//	snowed.UUID      → UUID (0x93)
//	string + uuid    → UUID (0x93)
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
	"fmt"
	"io"
	"reflect"
)

// Marshaler is the interface implemented by types that can encode themselves
// into Snowed binary format. The returned bytes must be exactly one complete,
// valid Snowed value, written as this package would write it: keys in NFC
// with no duplicates, and canonical decimals. They must not start with a
// Document Header (only the document's root has one), so a Marshaler that
// calls this package to build its output must use an [Encoder] with
// [Encoder.SetSuppressHeader]. Under [TargetV03] they must use the
// fixed-length Binary family (0x10–0x13), not 0x90–0xAF; under [TargetV04]
// either form is accepted, so a Marshaler that writes the fixed-length form
// works for both targets. The encoder checks all of this, and that the value
// fits in the remaining nesting depth, and returns an error otherwise. The
// bytes are written as returned, never rewritten.
type Marshaler interface {
	MarshalSnowed() ([]byte, error)
}

// Unmarshaler is the interface implemented by types that can decode themselves
// from Snowed binary format. It receives one value with no Document Header,
// in the 0.4 form whichever form the document used.
type Unmarshaler interface {
	UnmarshalSnowed([]byte) error
}

// Marshal encodes v into Snowed binary format for target 0.4 and returns the
// bytes, starting with a Document Header (0xFE 0x01). Arrays and Objects
// nested deeper than [DefaultMaxDepth] are an error. Use an [Encoder] to
// change the target ([Encoder.SetTarget]), leave out the header
// ([Encoder.SetSuppressHeader]) or change the depth limit.
func Marshal(v any) ([]byte, error) {
	var buf bytes.Buffer
	enc := NewEncoder(&buf)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

// Unmarshal decodes one Snowed document, an optional Document Header and the
// root value, into v, which must be a non-nil pointer. Trailing bytes after
// the root value are rejected.
func Unmarshal(data []byte, v any) error {
	r := newReader(data)
	if _, err := decodeDocument(r, v); err != nil {
		return err
	}
	if r.remaining() > 0 {
		return &unmarshalError{"trailing bytes after root value"}
	}
	return nil
}

// docHeader is a decoded document's Document Header, if any.
type docHeader struct {
	revision uint64
	present  bool
}

// decodeDocument decodes one document from r into v, which must be a
// non-nil pointer, and returns its Document Header.
func decodeDocument(r *reader, v any) (docHeader, error) {
	rv := reflect.ValueOf(v)
	if rv.Kind() != reflect.Ptr || rv.IsNil() {
		return docHeader{}, &unmarshalError{"Decode requires a non-nil pointer"}
	}
	val, rev, ok, err := decodeRoot(r)
	if err != nil {
		return docHeader{}, err
	}
	h := docHeader{revision: rev, present: ok}
	if sv, isValue := v.(*Value); isValue {
		*sv = val
		return h, nil
	}
	return h, assignValue(val, rv.Elem())
}

// Encoder writes Snowed-encoded values to an output stream. Each call to
// [Encoder.Encode] writes one document: for target 0.4, a Document Header
// and then the value.
type Encoder struct {
	w              io.Writer
	maxDepth       int
	target         Target
	suppressHeader bool
}

// NewEncoder returns a new Encoder that writes to w, for target 0.4 with a
// Document Header.
func NewEncoder(w io.Writer) *Encoder { return &Encoder{w: w, maxDepth: DefaultMaxDepth} }

// SetMaxDepth sets the maximum nesting depth of Arrays and Objects (§7.2).
// The root container counts as depth 1; scalars don't count. The default is
// DefaultMaxDepth (64), the same as [Decoder], so an Encoder never writes a
// document that a default Decoder rejects. Encoding a value nested deeper
// returns an error.
func (e *Encoder) SetMaxDepth(n int) { e.maxDepth = n }

// SetTarget sets the format version to write for (§7.4): [TargetV04], the
// default, or [TargetV03]. Any other value is an error, and leaves the
// target unchanged. Use [ParseTarget] to get a Target from a version string.
func (e *Encoder) SetTarget(t Target) error {
	if !t.valid() {
		return fmt.Errorf("snowed: unknown encoding target %v", t)
	}
	e.target = t
	return nil
}

// SetSuppressHeader sets whether to leave out the Document Header (§7.3)
// that target 0.4 writes before each root value. The default is false: the
// header is written. Target 0.3 never writes a header, whatever this says.
func (e *Encoder) SetSuppressHeader(suppress bool) { e.suppressHeader = suppress }

// Encode encodes v and writes it to the stream as one document: a Document
// Header (for target 0.4, unless suppressed) and then the value. Calling
// Encode several times writes several documents, each with its own header.
func (e *Encoder) Encode(v any) error {
	if !e.target.valid() {
		return fmt.Errorf("snowed: unknown encoding target %v", e.target)
	}
	st := &encodeState{Writer: e.w, maxDepth: e.maxDepth, target: e.target}
	if e.target == TargetV04 && !e.suppressHeader {
		if _, err := e.w.Write([]byte{headerByte, HeaderRevision}); err != nil {
			return err
		}
	}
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
	header   docHeader
}

// NewDecoder returns a new Decoder that reads from r. Each call to
// [Decoder.Decode] reads exactly one document from r and nothing after it,
// so r can carry further data. If r is an [io.ByteReader] (for example a
// [bufio.Reader]), its ReadByte is used for single bytes; otherwise each is
// a 1-byte Read, so wrap an unbuffered reader such as a network connection
// in a bufio.Reader, and keep reading from that.
func NewDecoder(r io.Reader) *Decoder { return &Decoder{r: r, maxDepth: DefaultMaxDepth} }

// SetMaxDepth sets the maximum nesting depth of Arrays and Objects (§7.2).
// The root container counts as depth 1; scalars don't count. The default is
// DefaultMaxDepth (64).
func (d *Decoder) SetMaxDepth(n int) { d.maxDepth = n }

// Decode reads one Snowed document from the stream, an optional Document
// Header and the root value, and stores the value in v, which must be a
// non-nil pointer. It reads no bytes after the root value. At the end of the
// stream, before any byte of a document, it returns [io.EOF].
func (d *Decoder) Decode(v any) error {
	d.header = docHeader{}
	if rv := reflect.ValueOf(v); rv.Kind() != reflect.Ptr || rv.IsNil() {
		return &unmarshalError{"Decode requires a non-nil pointer"}
	}
	data, err := readDocumentFrame(d.r, d.maxDepth)
	if err != nil {
		return err
	}
	r := newReader(data)
	r.maxDepth = d.maxDepth
	h, err := decodeDocument(r, v)
	if err != nil {
		return err
	}
	d.header = h
	return nil
}

// HeaderRevision returns the Document Header revision (§7.3) of the document
// the last successful [Decoder.Decode] read, and whether it had a header.
// Documents written for 0.3, or with the header suppressed, have none.
func (d *Decoder) HeaderRevision() (revision uint64, ok bool) {
	return d.header.revision, d.header.present
}
