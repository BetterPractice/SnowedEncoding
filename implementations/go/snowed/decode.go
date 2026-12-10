package snowed

import (
	"encoding/binary"
	"fmt"
	"math"
	"reflect"
	"strings"
	"time"
)

// unmarshalError is returned when bytes cannot be decoded.
type unmarshalError struct{ msg string }

func (e *unmarshalError) Error() string { return "snowed: " + e.msg }

// ── Low-level reader ─────────────────────────────────────────────────────────

type reader struct {
	data     []byte
	pos      int
	depth    int
	maxDepth int
	// strict additionally rejects input that decodes fine but that an
	// encoder must not write: keys not in NFC, duplicate keys, and
	// non-canonical decimals. Used to check a Marshaler's output.
	strict bool
	// target is the encoder's target when strict is set: the Binary-family
	// form a Marshaler's output must use (see checkMarshalerOutput).
	target Target
}

// DefaultMaxDepth is the default maximum nesting depth of Arrays and Objects
// (§7.2). The root container counts as depth 1; scalars don't count.
const DefaultMaxDepth = 64

func newReader(data []byte) *reader { return &reader{data: data, maxDepth: DefaultMaxDepth} }

// enter records entry into an Array or Object, failing past maxDepth.
func (r *reader) enter() error {
	if r.depth >= r.maxDepth {
		return &unmarshalError{fmt.Sprintf("nesting depth exceeds maximum of %d", r.maxDepth)}
	}
	r.depth++
	return nil
}

func (r *reader) remaining() int { return len(r.data) - r.pos }

func (r *reader) readByte() (byte, error) {
	if r.pos >= len(r.data) {
		return 0, &unmarshalError{"unexpected end of input"}
	}
	b := r.data[r.pos]
	r.pos++
	return b, nil
}

func (r *reader) readLE64() (uint64, error) {
	if r.pos+8 > len(r.data) {
		return 0, &unmarshalError{"unexpected end of input"}
	}
	v := binary.LittleEndian.Uint64(r.data[r.pos : r.pos+8])
	r.pos += 8
	return v, nil
}

func (r *reader) readBytes(n int) ([]byte, error) {
	if n < 0 || n > len(r.data)-r.pos {
		return nil, &unmarshalError{"unexpected end of input"}
	}
	b := r.data[r.pos : r.pos+n]
	r.pos += n
	return b, nil
}

// readVaruint reads a minimal unsigned LEB128 integer (§3.3). It rejects
// truncated input, encodings longer than 10 bytes or holding more than 64
// bits, and non-minimal encodings (a final 0x00 byte after the first).
// encoding/binary.Uvarint accepts non-minimal input, so it isn't used here.
func (r *reader) readVaruint() (uint64, error) {
	v, n, err := parseVaruint(r.data[r.pos:])
	if err != nil {
		return 0, err
	}
	r.pos += n
	return v, nil
}

// parseVaruint decodes a varuint from the start of b, returning the value and
// the number of bytes it occupies.
func parseVaruint(b []byte) (uint64, int, error) {
	var v uint64
	for i := 0; i < binary.MaxVarintLen64; i++ {
		if i >= len(b) {
			return 0, 0, &unmarshalError{"unexpected end of input in varuint"}
		}
		c := b[i]
		if i == binary.MaxVarintLen64-1 && c > 0x01 {
			return 0, 0, &unmarshalError{"varuint overflows 64 bits"}
		}
		v |= uint64(c&0x7F) << (7 * i)
		if c&0x80 == 0 {
			if c == 0 && i > 0 {
				return 0, 0, &unmarshalError{"non-minimal varuint"}
			}
			return v, i + 1, nil
		}
	}
	return 0, 0, &unmarshalError{"varuint longer than 10 bytes"}
}

// readPayload reads the n-byte payload of a Binary-family value, failing if
// fewer than n bytes remain.
func (r *reader) readPayload(n uint64) ([]byte, error) {
	if n > uint64(len(r.data)-r.pos) {
		return nil, &unmarshalError{"length prefix exceeds available data"}
	}
	return r.readBytes(int(n))
}

// ── Value decoder ─────────────────────────────────────────────────────────────

// decodeRoot reads one document (§7): an optional Document Header (§7.3) and
// the root value. It returns the header's revision and whether there was one.
// The revision's value never changes how the root value is parsed.
func decodeRoot(r *reader) (val Value, revision uint64, hasHeader bool, err error) {
	tb, err := r.readByte()
	if err != nil {
		return Value{}, 0, false, err
	}
	if tb == headerByte {
		revision, err = r.readVaruint()
		if err != nil {
			if ue, ok := err.(*unmarshalError); ok {
				err = &unmarshalError{"document header revision: " + ue.msg}
			}
			return Value{}, 0, false, err
		}
		hasHeader = true
		if r.remaining() == 0 {
			return Value{}, 0, false, &unmarshalError{"document header is not followed by a root value"}
		}
		if tb, err = r.readByte(); err != nil {
			return Value{}, 0, false, err
		}
	}
	val, err = decodeValueWithTypeByte(r, tb)
	return val, revision, hasHeader, err
}

// decodeValue reads and returns the next Value from r. A Document Header is
// not allowed here; use decodeRoot for a whole document.
func decodeValue(r *reader) (Value, error) {
	tb, err := r.readByte()
	if err != nil {
		return Value{}, err
	}
	return decodeValueWithTypeByte(r, tb)
}

// decodeValueWithTypeByte decodes a value whose type byte tb has been read.
// The type byte ranges are those of §4.3: unknown bytes below 0xB0 round
// down to their base type (§4.4); reserved bytes, Vector element types, the
// Document Header and the Sentinel are errors (§4.5).
func decodeValueWithTypeByte(r *reader, tb byte) (Value, error) {
	switch {
	// ── Null family (0x00–0x03) ──────────────────────────────────────────────
	case tb == 0x00 || tb == 0x01:
		return NullValue(), nil
	case tb == 0x02:
		return BoolValue(false), nil
	case tb == 0x03:
		return BoolValue(true), nil

	// ── Int family (0x04–0x07) ───────────────────────────────────────────────
	case tb >= 0x04 && tb <= 0x07:
		bits, err := r.readLE64()
		if err != nil {
			return Value{}, err
		}
		if tb == 0x05 {
			return UInt64Value(bits), nil
		}
		return Int64Value(int64(bits)), nil

	// ── Float family (0x08–0x0F) ─────────────────────────────────────────────
	case tb >= 0x08 && tb <= 0x0F:
		bits, err := r.readLE64()
		if err != nil {
			return Value{}, err
		}
		f := math.Float64frombits(bits)
		if tb == 0x09 {
			return DateTimeValue(f), nil
		}
		return Float64Value(f), nil

	// ── Binary family, fixed length (0x10–0x3F, §5.7.1) ──────────────────────
	case tb >= baseFixedBinary && tb <= 0x3F:
		// Accepted from a Marshaler for both targets: every 0.4 reader
		// decodes it, and it is the form target 0.3 needs.
		n, err := r.readLE64()
		if err != nil {
			return Value{}, err
		}
		payload, err := r.readPayload(n)
		if err != nil {
			return Value{}, err
		}
		return decodeBinaryFamily(r, tb-baseFixedBinary, payload)

	// ── Key-Value Array (0x41) ───────────────────────────────────────────────
	case tb == 0x41:
		return decodeKeyValueArray(r)

	// ── Array family (0x40–0x7F) ─────────────────────────────────────────────
	case tb >= 0x40 && tb <= 0x7F:
		if err := r.enter(); err != nil {
			return Value{}, err
		}
		defer func() { r.depth-- }()
		var elems []Value
		for {
			next, err := r.readByte()
			if err != nil {
				return Value{}, err
			}
			if next == 0xFF {
				break
			}
			v, err := decodeValueWithTypeByte(r, next)
			if err != nil {
				return Value{}, err
			}
			elems = append(elems, v)
		}
		return ArrayValue(elems), nil

	// ── Object family (0x80–0x8F) ────────────────────────────────────────────
	case tb >= baseObject && tb <= 0x8F:
		return decodeObject(r)

	// ── Binary family, varuint length (0x90–0xAF, §5.7) ──────────────────────
	case tb >= baseBinary && tb <= 0xAF:
		if r.strict {
			if r.target == TargetV03 {
				return Value{}, &unmarshalError{fmt.Sprintf("type byte 0x%02X can't be written for target 0.3; use the fixed-length form 0x%02X", tb, tb-0x80)}
			}
			if tb-baseBinary == subVector {
				return Value{}, &unmarshalError{"Vector (0x94) is not supported by this encoder"}
			}
		}
		n, err := r.readVaruint()
		if err != nil {
			return Value{}, err
		}
		payload, err := r.readPayload(n)
		if err != nil {
			return Value{}, err
		}
		return decodeBinaryFamily(r, tb-baseBinary, payload)
	}

	// Reserved, Vector element type, Document Header or Sentinel (§4.5).
	return Value{}, &unmarshalError{invalidTypeByte(tb)}
}

// decodeBinaryFamily turns a Binary-family payload into a value. sub is the
// type byte's offset from its base (0x10 or 0x90): both forms decode
// identically (§5.7.1). Unknown subtypes, Vector included, are Binary.
func decodeBinaryFamily(r *reader, sub byte, payload []byte) (Value, error) {
	switch sub {
	case subString:
		if !isValidUTF8(payload) {
			return Value{}, &unmarshalError{"string value contains invalid UTF-8"}
		}
		return StringValue(string(payload)), nil
	case subDecimal:
		if !isPlainDecimal(payload) {
			return Value{}, &unmarshalError{fmt.Sprintf("invalid decimal value %q", payload)}
		}
		if r.strict {
			if canon, _ := canonicalDecimal(string(payload)); canon != string(payload) {
				return Value{}, &unmarshalError{fmt.Sprintf("decimal value %q is not in canonical form %q", payload, canon)}
			}
		}
		return DecimalValue(string(payload)), nil
	case subUUID:
		if len(payload) != 16 {
			return Value{}, &unmarshalError{fmt.Sprintf("UUID payload must be 16 bytes, got %d", len(payload))}
		}
		var u UUID
		copy(u[:], payload)
		return UUIDValue(u), nil
	default:
		return BinaryValue(append([]byte(nil), payload...)), nil
	}
}

// decodeObject reads an Object's key-value pairs after its type byte.
func decodeObject(r *reader) (Value, error) {
	if err := r.enter(); err != nil {
		return Value{}, err
	}
	defer func() { r.depth-- }()
	m := make(map[string]Value)
	// rawKeys maps each NFC key to the raw key bytes it was read as, so
	// keys that differ only in normalization are caught (§6.1).
	var rawKeys map[string]string
	for {
		// Any byte is a key length here, 0x90–0xFF included (§4.5, §6).
		keyLen, err := r.readByte()
		if err != nil {
			return Value{}, err
		}
		if keyLen == 0x00 {
			break
		}
		keyBytes, err := r.readBytes(int(keyLen))
		if err != nil {
			return Value{}, err
		}
		if !isValidUTF8(keyBytes) {
			return Value{}, &unmarshalError{"object key contains invalid UTF-8"}
		}
		raw := string(keyBytes)
		key := normalizeKey(raw)
		if key != raw {
			if r.strict {
				return Value{}, &unmarshalError{fmt.Sprintf("object key %q is not in NFC", raw)}
			}
			if len(key) > 255 {
				// Every decoded key must be encodable again (§6.1).
				return Value{}, &unmarshalError{fmt.Sprintf("object key %q is %d bytes after NFC normalization, over the 255-byte limit", raw, len(key))}
			}
		}
		if key != raw || rawKeys != nil {
			if rawKeys == nil {
				// First non-NFC key: backfill the keys seen so far,
				// which were all already NFC.
				rawKeys = make(map[string]string, len(m)+1)
				for k := range m {
					rawKeys[k] = k
				}
			}
			if prev, ok := rawKeys[key]; ok && prev != raw {
				return Value{}, &unmarshalError{fmt.Sprintf("object keys %q and %q are equal after NFC normalization", prev, raw)}
			}
			rawKeys[key] = raw
		}
		vt, err := r.readByte()
		if err != nil {
			return Value{}, err
		}
		if vt == 0xFF {
			break
		}
		val, err := decodeValueWithTypeByte(r, vt)
		if err != nil {
			return Value{}, err
		}
		if r.strict {
			if _, dup := m[key]; dup {
				return Value{}, &unmarshalError{fmt.Sprintf("duplicate object key %q", key)}
			}
		}
		m[key] = val // last value wins on duplicate keys
	}
	return ObjectValue(m), nil
}

// decodeKeyValueArray reads the pairs of a Key-Value Array (§5.11.1) after
// its 0x41 type byte. Every element must be a pair Object with exactly the
// keys "k" and "v"; two pairs with equal keys are an error.
func decodeKeyValueArray(r *reader) (Value, error) {
	if err := r.enter(); err != nil {
		return Value{}, err
	}
	defer func() { r.depth-- }()
	pairs := []KeyValuePair{}
	// seen holds each key's canonical encoding (see canonicalKey).
	seen := make(map[string]struct{})
	for {
		next, err := r.readByte()
		if err != nil {
			return Value{}, err
		}
		if next == 0xFF {
			break
		}
		if msg := invalidTypeByte(next); msg != "" {
			return Value{}, &unmarshalError{fmt.Sprintf("Key-Value Array element %d: %s", len(pairs), msg)}
		}
		if next < baseObject || next > 0x8F {
			return Value{}, &unmarshalError{fmt.Sprintf("Key-Value Array element %d is not an Object (type byte 0x%02X)", len(pairs), next)}
		}
		p, err := decodePair(r)
		if err != nil {
			return Value{}, fmt.Errorf("Key-Value Array element %d: %w", len(pairs), err)
		}
		ck, err := canonicalKey(p.Key)
		if err != nil {
			return Value{}, err
		}
		if _, dup := seen[ck]; dup {
			return Value{}, &unmarshalError{fmt.Sprintf("duplicate Key-Value Array key %s", describeKey(p.Key))}
		}
		seen[ck] = struct{}{}
		pairs = append(pairs, p)
	}
	return KeyValueArrayValue(pairs), nil
}

// decodePair reads a pair Object after its type byte.
func decodePair(r *reader) (KeyValuePair, error) {
	if err := r.enter(); err != nil {
		return KeyValuePair{}, err
	}
	defer func() { r.depth-- }()
	var p KeyValuePair
	var haveK, haveV bool
	for {
		keyLen, err := r.readByte()
		if err != nil {
			return p, err
		}
		if keyLen == 0x00 {
			break
		}
		keyBytes, err := r.readBytes(int(keyLen))
		if err != nil {
			return p, err
		}
		key := string(keyBytes)
		if key != "k" && key != "v" {
			return p, &unmarshalError{fmt.Sprintf("pair Object has key %q; only \"k\" and \"v\" are allowed", key)}
		}
		if (key == "k" && haveK) || (key == "v" && haveV) {
			return p, &unmarshalError{fmt.Sprintf("pair Object has key %q twice", key)}
		}
		if r.strict && key == "k" && haveV {
			return p, &unmarshalError{"pair Object writes \"v\" before \"k\""}
		}
		vt, err := r.readByte()
		if err != nil {
			return p, err
		}
		if vt == 0xFF {
			break
		}
		val, err := decodeValueWithTypeByte(r, vt)
		if err != nil {
			return p, err
		}
		if key == "k" {
			p.Key, haveK = val, true
		} else {
			p.Value, haveV = val, true
		}
	}
	if !haveK {
		return p, &unmarshalError{"pair Object has no \"k\""}
	}
	if !haveV {
		return p, &unmarshalError{"pair Object has no \"v\""}
	}
	return p, nil
}

// canonicalKey returns the canonical encoding of a decoded key, used to
// compare Key-Value Array keys by Snowed type and value (§5.11.1): Float64
// and DateTime by bit pattern, Decimals in canonical form, Object keys
// (already NFC from decoding) sorted, and Arrays and Objects element by
// element.
func canonicalKey(v Value) (string, error) {
	buf := &bytesBuffer{}
	if err := encodeValue(&encodeState{Writer: buf, maxDepth: math.MaxInt}, v); err != nil {
		return "", err
	}
	return string(buf.b), nil
}

// isPlainDecimal reports whether b is a decimal in plain notation (§5.9):
// an optional '-', one or more digits, optionally '.' and one or more digits.
func isPlainDecimal(b []byte) bool {
	i := 0
	if i < len(b) && b[i] == '-' {
		i++
	}
	digits := func() int {
		start := i
		for i < len(b) && b[i] >= '0' && b[i] <= '9' {
			i++
		}
		return i - start
	}
	if digits() == 0 {
		return false
	}
	if i < len(b) && b[i] == '.' {
		i++
		if digits() == 0 {
			return false
		}
	}
	return i == len(b)
}

// ── Reflection-based struct decoder ──────────────────────────────────────────

// decodeInto decodes the next value from r into the Go value pointed to by dst.
func decodeInto(r *reader, dst reflect.Value) error {
	// Read the raw value first.
	v, err := decodeValue(r)
	if err != nil {
		return err
	}
	return assignValue(v, dst)
}

// assignValue assigns a decoded Value into the Go value dst.
func assignValue(v Value, dst reflect.Value) error {
	// Check for Unmarshaler interface.
	if dst.CanAddr() {
		if u, ok := dst.Addr().Interface().(Unmarshaler); ok {
			// Re-encode to []byte for the interface.
			// We pass the Value via a small helper.
			return unmarshalIntoUnmarshaler(v, u)
		}
	}

	// Dereference / allocate pointers.
	for dst.Kind() == reflect.Ptr {
		if v.Type == TypeNull {
			// nil out the pointer
			dst.Set(reflect.Zero(dst.Type()))
			return nil
		}
		if dst.IsNil() {
			dst.Set(reflect.New(dst.Type().Elem()))
		}
		dst = dst.Elem()
	}

	// Check well-known target types.
	if dst.Type() == reflect.TypeOf(time.Time{}) {
		if v.Type != TypeDateTime {
			return typeMismatch("time.Time", v.Type)
		}
		ms := int64(v.DateTime)
		dst.Set(reflect.ValueOf(time.UnixMilli(ms).UTC()))
		return nil
	}

	if dst.Type() == reflect.TypeOf(UUID{}) {
		if v.Type != TypeUUID {
			return typeMismatch("snowed.UUID", v.Type)
		}
		dst.Set(reflect.ValueOf(v.UUID))
		return nil
	}

	// Check for Value target.
	if dst.Type() == reflect.TypeOf(Value{}) {
		dst.Set(reflect.ValueOf(v))
		return nil
	}

	switch dst.Kind() {
	case reflect.Bool:
		if v.Type != TypeBool {
			return typeMismatch("bool", v.Type)
		}
		dst.SetBool(v.Bool)

	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		switch v.Type {
		case TypeInt64:
			dst.SetInt(v.Int64)
		case TypeUInt64:
			dst.SetInt(int64(v.UInt64))
		default:
			return typeMismatch(dst.Kind().String(), v.Type)
		}

	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
		switch v.Type {
		case TypeUInt64:
			dst.SetUint(v.UInt64)
		case TypeInt64:
			dst.SetUint(uint64(v.Int64))
		default:
			return typeMismatch(dst.Kind().String(), v.Type)
		}

	case reflect.Float32, reflect.Float64:
		if v.Type != TypeFloat64 && v.Type != TypeDateTime {
			return typeMismatch(dst.Kind().String(), v.Type)
		}
		dst.SetFloat(v.Float64)

	case reflect.String:
		switch v.Type {
		case TypeString:
			dst.SetString(v.String)
		case TypeDecimal:
			dst.SetString(v.Decimal)
		case TypeUUID:
			// UUID arriving on an untagged string field is an error.
			return &unmarshalError{"cannot decode UUID into untagged string field; add `snowed:\",uuid\"` tag"}
		default:
			return typeMismatch("string", v.Type)
		}

	case reflect.Slice:
		if dst.Type().Elem().Kind() == reflect.Uint8 {
			// []byte ← Binary
			if v.Type == TypeNull {
				dst.Set(reflect.Zero(dst.Type()))
				return nil
			}
			if v.Type != TypeBinary {
				return typeMismatch("[]byte", v.Type)
			}
			dst.Set(reflect.ValueOf(append([]byte(nil), v.Binary...)))
			return nil
		}
		if v.Type == TypeNull {
			dst.Set(reflect.Zero(dst.Type()))
			return nil
		}
		if v.Type != TypeArray {
			return typeMismatch("slice", v.Type)
		}
		sl := reflect.MakeSlice(dst.Type(), len(v.Array), len(v.Array))
		for i, elem := range v.Array {
			if err := assignValue(elem, sl.Index(i)); err != nil {
				return err
			}
		}
		dst.Set(sl)

	case reflect.Map:
		if v.Type == TypeNull {
			dst.Set(reflect.Zero(dst.Type()))
			return nil
		}
		return assignMap(v, dst)

	case reflect.Struct:
		if v.Type == TypeNull {
			dst.Set(reflect.Zero(dst.Type()))
			return nil
		}
		switch v.Type {
		case TypeObject:
			return assignObject(v.Object, dst)
		case TypeKeyValueArray:
			fields, err := recordFieldsFromPairs(v.Pairs)
			if err != nil {
				return err
			}
			return assignObject(fields, dst)
		default:
			return typeMismatch("struct", v.Type)
		}

	default:
		return &unmarshalError{fmt.Sprintf("unsupported target type %s", dst.Type())}
	}
	return nil
}

// assignMap decodes a Key-Value Array or an Object into a Go map (§5.11.1).
// A Key-Value Array's keys are decoded as values of the map's key type. An
// Object's keys are decoded as String values, so a non-empty Object only
// fits maps whose key type accepts a String. A key the map already holds by
// Go equality (for example Float64 0.0 and -0.0, distinct on the wire) is an
// error.
func assignMap(v Value, dst reflect.Value) error {
	t := dst.Type()
	var pairs []KeyValuePair
	switch v.Type {
	case TypeKeyValueArray:
		pairs = v.Pairs
	case TypeObject:
		pairs = make([]KeyValuePair, 0, len(v.Object))
		for k, val := range v.Object {
			pairs = append(pairs, KeyValuePair{Key: StringValue(k), Value: val})
		}
	default:
		return typeMismatch("map", v.Type)
	}
	m := reflect.MakeMapWithSize(t, len(pairs))
	for _, p := range pairs {
		kv := reflect.New(t.Key()).Elem()
		if err := assignValue(p.Key, kv); err != nil {
			return fmt.Errorf("map key %s: %w", describeKey(p.Key), err)
		}
		if m.MapIndex(kv).IsValid() {
			return &unmarshalError{fmt.Sprintf("duplicate key %v in %s", kv, t)}
		}
		ev := reflect.New(t.Elem()).Elem()
		if err := assignValue(p.Value, ev); err != nil {
			return fmt.Errorf("map key %s: %w", describeKey(p.Key), err)
		}
		m.SetMapIndex(kv, ev)
	}
	dst.Set(m)
	return nil
}

// recordFieldsFromPairs turns a Key-Value Array into a record's fields
// (§5.11.1): every key must be a String, normalized to NFC; two keys equal
// after normalization are an error.
func recordFieldsFromPairs(pairs []KeyValuePair) (map[string]Value, error) {
	fields := make(map[string]Value, len(pairs))
	raws := make(map[string]string, len(pairs))
	for _, p := range pairs {
		if p.Key.Type != TypeString {
			return nil, &unmarshalError{fmt.Sprintf("cannot decode Key-Value Array with %s key into struct; record keys must be Strings", valueTypeName(p.Key.Type))}
		}
		raw := p.Key.String
		key := normalizeKey(raw)
		if prev, ok := raws[key]; ok {
			return nil, &unmarshalError{fmt.Sprintf("record keys %q and %q are equal after NFC normalization", prev, raw)}
		}
		raws[key] = raw
		fields[key] = p.Value
	}
	return fields, nil
}

func assignObject(m map[string]Value, dst reflect.Value) error {
	t := dst.Type()
	// Build NFC name→field index map. Two fields with the same NFC name
	// are an error, as they are on encode (§6.1).
	fieldMap := make(map[string]int, t.NumField())
	for i := range t.NumField() {
		f := t.Field(i)
		if !f.IsExported() {
			continue
		}
		tag := parseFieldTag(f)
		if tag.skip {
			continue
		}
		key := normalizeKey(tag.name)
		if j, ok := fieldMap[key]; ok {
			prev := parseFieldTag(t.Field(j)).name
			if prev == tag.name {
				return &unmarshalError{fmt.Sprintf("%s: fields %s and %s have the same key %q", t, t.Field(j).Name, f.Name, tag.name)}
			}
			return &unmarshalError{fmt.Sprintf("%s: field keys %q (%s) and %q (%s) are equal after NFC normalization", t, prev, t.Field(j).Name, tag.name, f.Name)}
		}
		fieldMap[key] = i
	}

	for key, val := range m {
		idx, ok := fieldMap[key]
		if !ok {
			continue // unknown fields are silently ignored
		}
		f := t.Field(idx)
		tag := parseFieldTag(f)
		fv := dst.Field(idx)

		if err := assignFieldValue(val, fv, tag); err != nil {
			return fmt.Errorf("field %q: %w", key, err)
		}
	}
	return nil
}

// assignFieldValue handles tag modifiers (decimal, uuid) on decode.
func assignFieldValue(v Value, dst reflect.Value, tag fieldTag) error {
	// Dereference / allocate pointers.
	for dst.Kind() == reflect.Ptr {
		if v.Type == TypeNull {
			dst.Set(reflect.Zero(dst.Type()))
			return nil
		}
		if dst.IsNil() {
			dst.Set(reflect.New(dst.Type().Elem()))
		}
		dst = dst.Elem()
	}

	if tag.decimal {
		if dst.Kind() != reflect.String {
			return &unmarshalError{"decimal tag requires a string field"}
		}
		if v.Type != TypeDecimal {
			return typeMismatch("decimal string", v.Type)
		}
		dst.SetString(v.Decimal)
		return nil
	}

	if tag.uuid {
		if dst.Kind() != reflect.String {
			return &unmarshalError{"uuid tag requires a string field"}
		}
		if v.Type != TypeUUID {
			return typeMismatch("UUID string", v.Type)
		}
		dst.SetString(v.UUID.String())
		return nil
	}

	return assignValue(v, dst)
}

// unmarshalIntoUnmarshaler re-encodes a Value and calls UnmarshalSnowed.
func unmarshalIntoUnmarshaler(v Value, u Unmarshaler) error {
	// Use an in-memory buffer to produce the bytes.
	// v already passed the decoder's depth check, which may be above the
	// encoder default, so don't limit the re-encode.
	buf := &bytesBuffer{}
	if err := encodeValue(&encodeState{Writer: buf, maxDepth: math.MaxInt}, v); err != nil {
		return err
	}
	return u.UnmarshalSnowed(buf.b)
}

// bytesBuffer is a minimal io.Writer backed by a []byte.
type bytesBuffer struct{ b []byte }

func (bb *bytesBuffer) Write(p []byte) (int, error) {
	bb.b = append(bb.b, p...)
	return len(p), nil
}

// ── Helpers ───────────────────────────────────────────────────────────────────

func typeMismatch(want string, got ValueType) error {
	return &unmarshalError{fmt.Sprintf("cannot decode %s (0x%02X) into %s", valueTypeName(got), got, want)}
}

func valueTypeName(t ValueType) string {
	names := map[ValueType]string{
		TypeNull: "Null", TypeBool: "Bool", TypeInt64: "Int64",
		TypeUInt64: "UInt64", TypeFloat64: "Float64", TypeDateTime: "DateTime",
		TypeBinary: "Binary", TypeString: "String", TypeDecimal: "Decimal",
		TypeUUID: "UUID", TypeArray: "Array", TypeKeyValueArray: "KeyValueArray",
		TypeObject: "Object",
	}
	if n, ok := names[t]; ok {
		return n
	}
	return fmt.Sprintf("0x%02X", uint8(t))
}

func isValidUTF8(b []byte) bool {
	s := string(b)
	return strings.ToValidUTF8(s, "\uFFFD") == s
}
