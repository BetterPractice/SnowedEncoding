package snowed

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"io"
	"math"
	"reflect"
	"sort"
	"strings"
	"time"
)

// marshalError is returned when a value cannot be encoded.
type marshalError struct{ msg string }

func (e *marshalError) Error() string { return "snowed: " + e.msg }

// encodeState carries the output stream and the current nesting depth through
// an encode. It embeds the io.Writer so the write helpers accept it directly.
type encodeState struct {
	io.Writer
	depth    int
	maxDepth int
	// target selects the Binary-family form (§7.4). Nested states built
	// for map keys copy it, so a whole document uses one form.
	target Target
}

// enter records entry into an Array or Object, failing past maxDepth (§7.2).
// The root container is depth 1; scalars don't count. Because pointers are
// followed during reflection, this also stops a self-referential structure
// before it can exhaust the stack. Callers must defer w.leave().
func (w *encodeState) enter() error {
	if w.depth >= w.maxDepth {
		return &marshalError{fmt.Sprintf("nesting depth exceeds maximum of %d", w.maxDepth)}
	}
	w.depth++
	return nil
}

func (w *encodeState) leave() { w.depth-- }

// ── Low-level write helpers ──────────────────────────────────────────────────

func writeByte(w io.Writer, b byte) error {
	_, err := w.Write([]byte{b})
	return err
}

func writeLE64(w io.Writer, v uint64) error {
	var buf [8]byte
	binary.LittleEndian.PutUint64(buf[:], v)
	_, err := w.Write(buf[:])
	return err
}

// writeVaruint writes v as a minimal unsigned LEB128 integer (§3.3), the
// length field of the Binary family.
func writeVaruint(w io.Writer, v uint64) error {
	var buf [binary.MaxVarintLen64]byte
	n := binary.PutUvarint(buf[:], v)
	_, err := w.Write(buf[:n])
	return err
}

// writeBinaryFamily writes a Binary-family value: Binary, String, Decimal or
// UUID, chosen by sub. Target 0.4 writes the varuint form, 0x90–0x93 (§5.7);
// target 0.3 writes the fixed-length form, 0x10–0x13 (§5.7.1).
func writeBinaryFamily(w *encodeState, sub byte, b []byte) error {
	if w.target == TargetV03 {
		if err := writeByte(w, baseFixedBinary+sub); err != nil {
			return err
		}
		if err := writeLE64(w, uint64(len(b))); err != nil {
			return err
		}
	} else {
		if err := writeByte(w, baseBinary+sub); err != nil {
			return err
		}
		if err := writeVaruint(w, uint64(len(b))); err != nil {
			return err
		}
	}
	_, err := w.Write(b)
	return err
}

// ── Value encoder ────────────────────────────────────────────────────────────

// encodeValue writes a snowed.Value to w.
func encodeValue(w *encodeState, v Value) error {
	switch v.Type {
	case TypeNull:
		return writeByte(w, 0x00)

	case TypeBool:
		if v.Bool {
			return writeByte(w, 0x03)
		}
		return writeByte(w, 0x02)

	case TypeInt64:
		if err := writeByte(w, 0x04); err != nil {
			return err
		}
		return writeLE64(w, uint64(v.Int64))

	case TypeUInt64:
		if err := writeByte(w, 0x05); err != nil {
			return err
		}
		return writeLE64(w, v.UInt64)

	case TypeFloat64:
		if err := writeByte(w, 0x08); err != nil {
			return err
		}
		return writeLE64(w, math.Float64bits(v.Float64))

	case TypeDateTime:
		if err := writeByte(w, 0x09); err != nil {
			return err
		}
		return writeLE64(w, math.Float64bits(v.DateTime))

	case TypeBinary:
		return writeBinaryFamily(w, subBinary, v.Binary)

	case TypeString:
		return encodeString(w, v.String)

	case TypeDecimal:
		canon, err := canonicalDecimal(v.Decimal)
		if err != nil {
			return err
		}
		return writeBinaryFamily(w, subDecimal, []byte(canon))

	case TypeUUID:
		return encodeUUID(w, v.UUID)

	case TypeArray:
		if err := w.enter(); err != nil {
			return err
		}
		defer w.leave()
		if err := writeByte(w, 0x40); err != nil {
			return err
		}
		for _, elem := range v.Array {
			if err := encodeValue(w, elem); err != nil {
				return err
			}
		}
		return writeByte(w, 0xFF)

	case TypeKeyValueArray:
		return encodeKeyValueArray(w, v.Pairs)

	case TypeObject:
		if err := w.enter(); err != nil {
			return err
		}
		defer w.leave()
		if err := writeByte(w, 0x80); err != nil {
			return err
		}
		// Normalize keys to NFC (§6.1) and sort for deterministic output.
		raw := make([]string, 0, len(v.Object))
		for k := range v.Object {
			raw = append(raw, k)
		}
		keys, err := normalizeEncodeKeys(raw, "object")
		if err != nil {
			return err
		}
		for _, k := range keys {
			if err := writeKey(w, k.nfc); err != nil {
				return err
			}
			if err := encodeValue(w, v.Object[k.raw]); err != nil {
				return err
			}
		}
		return writeByte(w, 0x00) // zero-length key terminates

	default:
		return &marshalError{fmt.Sprintf("unknown ValueType 0x%02X", v.Type)}
	}
}

// ── Reflection-based struct encoder ─────────────────────────────────────────

// encodeReflect encodes an arbitrary Go value via reflection.
func encodeReflect(w *encodeState, v reflect.Value) error {
	// Dereference pointers; nil pointer → Null.
	for v.Kind() == reflect.Ptr || v.Kind() == reflect.Interface {
		if v.IsNil() {
			return writeByte(w, 0x00)
		}
		v = v.Elem()
	}

	// Check for Marshaler interface, with a pointer receiver when v is
	// addressable, else a value receiver.
	var m Marshaler
	if v.CanAddr() {
		m, _ = v.Addr().Interface().(Marshaler)
	}
	if m == nil && v.CanInterface() {
		m, _ = v.Interface().(Marshaler)
	}
	if m != nil {
		b, err := m.MarshalSnowed()
		if err != nil {
			return err
		}
		if err := checkMarshalerOutput(w, b); err != nil {
			if len(b) > 0 && b[0] == headerByte {
				err = fmt.Errorf("output starts with a Document Header; encode it with Encoder.SetSuppressHeader(true), since only the document's root may have one")
			}
			return &marshalError{fmt.Sprintf("%T.MarshalSnowed: %v", m, err)}
		}
		_, err = w.Write(b)
		return err
	}

	// Check well-known types.
	iface := v.Interface()

	if t, ok := iface.(time.Time); ok {
		return encodeTime(w, t)
	}
	if u, ok := iface.(UUID); ok {
		return encodeUUID(w, u)
	}

	switch v.Kind() {
	case reflect.Bool:
		if v.Bool() {
			return writeByte(w, 0x03)
		}
		return writeByte(w, 0x02)

	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		if err := writeByte(w, 0x04); err != nil {
			return err
		}
		return writeLE64(w, uint64(v.Int()))

	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
		if err := writeByte(w, 0x05); err != nil {
			return err
		}
		return writeLE64(w, v.Uint())

	case reflect.Float32, reflect.Float64:
		if err := writeByte(w, 0x08); err != nil {
			return err
		}
		return writeLE64(w, math.Float64bits(v.Float()))

	case reflect.String:
		return encodeString(w, v.String())

	case reflect.Slice:
		if v.Type().Elem().Kind() == reflect.Uint8 {
			// []byte → Binary
			if v.IsNil() {
				return writeByte(w, 0x00)
			}
			return writeBinaryFamily(w, subBinary, v.Bytes())
		}
		if v.IsNil() {
			return writeByte(w, 0x00)
		}
		return encodeSlice(w, v)

	case reflect.Array:
		// [16]byte treated as UUID handled above via iface check.
		return encodeSlice(w, v)

	case reflect.Map:
		if v.IsNil() {
			return writeByte(w, 0x00)
		}
		return encodeMap(w, v)

	case reflect.Struct:
		return encodeStruct(w, v)

	default:
		return &marshalError{fmt.Sprintf("unsupported type %s", v.Type())}
	}
}

// checkMarshalerOutput verifies that b, returned by a Marshaler, is exactly
// one valid Snowed value that the encoder itself could have written: it
// passes the decoder's checks, nests no deeper than the depth budget left at
// this point, has keys already in NFC with no duplicates, and has canonical
// decimals. It must not start with a Document Header, which only the root
// may have; the decoder rejects 0xFE in value position. For target 0.3 it
// must not use the varuint Binary family (0x90–0xAF), which 0.3 readers
// misread. For target 0.4 the fixed-length form (0x10–0x13) is accepted,
// since every 0.4 reader decodes it: it lets one Marshaler serve both
// targets. 0x94 is rejected: it's set aside for Vector (planned for 0.5)
// and must not be written. Output is written as returned, never rewritten.
func checkMarshalerOutput(w *encodeState, b []byte) error {
	r := &reader{data: b, maxDepth: w.maxDepth - w.depth, strict: true, target: w.target}
	if _, err := decodeValue(r); err != nil {
		return err
	}
	if r.pos != len(b) {
		return fmt.Errorf("%d trailing bytes after the value", len(b)-r.pos)
	}
	return nil
}

func encodeTime(w io.Writer, t time.Time) error {
	ms := float64(t.UTC().UnixMilli())
	if err := writeByte(w, 0x09); err != nil {
		return err
	}
	return writeLE64(w, math.Float64bits(ms))
}

func encodeUUID(w *encodeState, u UUID) error {
	return writeBinaryFamily(w, subUUID, u[:])
}

func encodeString(w *encodeState, s string) error {
	return writeBinaryFamily(w, subString, []byte(s))
}

func encodeSlice(w *encodeState, v reflect.Value) error {
	if err := w.enter(); err != nil {
		return err
	}
	defer w.leave()
	if err := writeByte(w, 0x40); err != nil {
		return err
	}
	for i := range v.Len() {
		if err := encodeReflect(w, v.Index(i)); err != nil {
			return err
		}
	}
	return writeByte(w, 0xFF)
}

// encodeMap writes a Go map as a Key-Value Array (§5.11.1). Keys of any
// type the encoder supports are written as ordinary values: a string key is
// a String value, not an object key, so it isn't normalized and has no length
// limit. Pairs are sorted by their encoded key bytes for deterministic
// output. Two keys that are distinct in Go but encode to the same bytes (for
// example int(1) and int64(1) in a map[any]V) are an error.
func encodeMap(w *encodeState, v reflect.Value) error {
	if err := w.enter(); err != nil {
		return err
	}
	defer w.leave()

	type entry struct {
		key []byte
		val reflect.Value
	}
	entries := make([]entry, 0, v.Len())
	// Keys sit inside a pair Object, one level below the Key-Value Array.
	keyState := &encodeState{depth: w.depth + 1, maxDepth: w.maxDepth, target: w.target}
	iter := v.MapRange()
	for iter.Next() {
		buf := &bytesBuffer{}
		keyState.Writer = buf
		if err := encodeReflect(keyState, iter.Key()); err != nil {
			return err
		}
		entries = append(entries, entry{key: buf.b, val: iter.Value()})
	}
	sort.Slice(entries, func(i, j int) bool { return bytes.Compare(entries[i].key, entries[j].key) < 0 })
	for i := 1; i < len(entries); i++ {
		if bytes.Equal(entries[i-1].key, entries[i].key) {
			return &marshalError{fmt.Sprintf("map %s has two keys that encode to the same value", v.Type())}
		}
	}

	if err := writeByte(w, 0x41); err != nil {
		return err
	}
	for _, e := range entries {
		if err := writePair(w, e.key, func() error { return encodeReflect(w, e.val) }); err != nil {
			return err
		}
	}
	return writeByte(w, 0xFF)
}

// writePair writes one pair Object of a Key-Value Array: key k (already
// encoded) and then the value written by writeValue. It counts the pair
// Object toward the nesting depth (§7.2).
func writePair(w *encodeState, key []byte, writeValue func() error) error {
	if err := w.enter(); err != nil {
		return err
	}
	defer w.leave()
	if _, err := w.Write([]byte{0x80, 0x01, 'k'}); err != nil {
		return err
	}
	if _, err := w.Write(key); err != nil {
		return err
	}
	if _, err := w.Write([]byte{0x01, 'v'}); err != nil {
		return err
	}
	if err := writeValue(); err != nil {
		return err
	}
	return writeByte(w, 0x00)
}

// encodeKeyValueArray writes a dynamic Key-Value Array in pair order. Two
// pairs with equal keys (§5.11.1, compared by canonical encoding) are an
// error, since a decoder must reject them.
func encodeKeyValueArray(w *encodeState, pairs []KeyValuePair) error {
	if err := w.enter(); err != nil {
		return err
	}
	defer w.leave()
	if err := writeByte(w, 0x41); err != nil {
		return err
	}
	seen := make(map[string]struct{}, len(pairs))
	keyState := &encodeState{depth: w.depth + 1, maxDepth: w.maxDepth, target: w.target}
	for _, p := range pairs {
		buf := &bytesBuffer{}
		keyState.Writer = buf
		if err := encodeValue(keyState, p.Key); err != nil {
			return err
		}
		if _, dup := seen[string(buf.b)]; dup {
			return &marshalError{fmt.Sprintf("duplicate Key-Value Array key %s", describeKey(p.Key))}
		}
		seen[string(buf.b)] = struct{}{}
		val := p.Value
		if err := writePair(w, buf.b, func() error { return encodeValue(w, val) }); err != nil {
			return err
		}
	}
	return writeByte(w, 0xFF)
}

// describeKey renders a Key-Value Array key for error messages.
func describeKey(v Value) string {
	switch v.Type {
	case TypeString:
		return fmt.Sprintf("%q", v.String)
	case TypeInt64:
		return fmt.Sprintf("%d", v.Int64)
	case TypeUInt64:
		return fmt.Sprintf("%d", v.UInt64)
	case TypeFloat64:
		return fmt.Sprintf("%v", v.Float64)
	case TypeUUID:
		return v.UUID.String()
	case TypeDecimal:
		return v.Decimal
	}
	return valueTypeName(v.Type)
}

func encodeStruct(w *encodeState, v reflect.Value) error {
	if err := w.enter(); err != nil {
		return err
	}
	defer w.leave()
	t := v.Type()

	// Collect fields that will be written.
	type fieldEntry struct {
		key string
		val reflect.Value
		tag fieldTag
	}
	var fields []fieldEntry

	for i := range t.NumField() {
		f := t.Field(i)
		if !f.IsExported() {
			continue
		}
		tag := parseFieldTag(f)
		if tag.skip {
			continue
		}
		fv := v.Field(i)
		if tag.omitempty && isEmptyValue(fv) {
			continue
		}
		fields = append(fields, fieldEntry{key: tag.name, val: fv, tag: tag})
	}

	// Normalize field names to NFC (§6.1), reject collisions, and sort for
	// deterministic output.
	raw := make([]string, len(fields))
	byName := make(map[string]fieldEntry, len(fields))
	for i, fe := range fields {
		raw[i] = fe.key
		byName[fe.key] = fe
	}
	keys, err := normalizeEncodeKeys(raw, "field")
	if err != nil {
		return err
	}

	if err := writeByte(w, 0x80); err != nil {
		return err
	}
	for _, k := range keys {
		fe := byName[k.raw]
		if err := writeKey(w, k.nfc); err != nil {
			return err
		}
		if err := encodeFieldValue(w, fe.val, fe.tag); err != nil {
			return err
		}
	}
	return writeByte(w, 0x00)
}

// encodeFieldValue applies tag modifiers (decimal, uuid) before encoding.
func encodeFieldValue(w *encodeState, v reflect.Value, tag fieldTag) error {
	// Dereference pointers.
	for v.Kind() == reflect.Ptr {
		if v.IsNil() {
			return writeByte(w, 0x00)
		}
		v = v.Elem()
	}

	if tag.decimal {
		if v.Kind() != reflect.String {
			return &marshalError{"decimal tag requires a string field"}
		}
		canon, err := canonicalDecimal(v.String())
		if err != nil {
			return &marshalError{fmt.Sprintf("field %q: %v", tag.name, err)}
		}
		return writeBinaryFamily(w, subDecimal, []byte(canon))
	}

	if tag.uuid {
		if v.Kind() != reflect.String {
			return &marshalError{"uuid tag requires a string field"}
		}
		u, err := ParseUUID(v.String())
		if err != nil {
			return &marshalError{fmt.Sprintf("field %q: %v", tag.name, err)}
		}
		return encodeUUID(w, u)
	}

	return encodeReflect(w, v)
}

// ── Tag parsing ──────────────────────────────────────────────────────────────

type fieldTag struct {
	name      string
	skip      bool
	omitempty bool
	decimal   bool
	uuid      bool
}

func parseFieldTag(f reflect.StructField) fieldTag {
	raw := f.Tag.Get("snowed")
	if raw == "-" {
		return fieldTag{skip: true}
	}
	parts := strings.Split(raw, ",")
	name := parts[0]
	if name == "" {
		name = f.Name
	}
	tag := fieldTag{name: name}
	for _, opt := range parts[1:] {
		switch opt {
		case "omitempty":
			tag.omitempty = true
		case "decimal":
			tag.decimal = true
			tag.omitempty = true // empty string decimal makes no sense to encode
		case "uuid":
			tag.uuid = true
		}
	}
	return tag
}

// ── Helpers ──────────────────────────────────────────────────────────────────

func isEmptyValue(v reflect.Value) bool {
	switch v.Kind() {
	case reflect.String:
		return v.Len() == 0
	case reflect.Bool:
		return !v.Bool()
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		return v.Int() == 0
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
		return v.Uint() == 0
	case reflect.Float32, reflect.Float64:
		return v.Float() == 0
	case reflect.Slice, reflect.Map:
		return v.IsNil()
	case reflect.Ptr, reflect.Interface:
		return v.IsNil()
	}
	return false
}
