package snowed_test

import (
	"bytes"
	"encoding/binary"
	"errors"
	"io"
	"strings"
	"testing"
	"testing/iotest"
	"time"

	"snowed/snowed"
)

// ── Helpers ──────────────────────────────────────────────────────────────────

// binaryFamily builds a Binary-family value with type byte tb: a fixed 8-byte
// length for 0x10–0x3F (§5.7.1), a varuint length for 0x90–0xAF (§5.7).
func binaryFamily(tb byte, payload []byte) []byte {
	out := []byte{tb}
	if tb < 0x40 {
		out = binary.LittleEndian.AppendUint64(out, uint64(len(payload)))
	} else {
		out = binary.AppendUvarint(out, uint64(len(payload)))
	}
	return append(out, payload...)
}

var testUUID = snowed.UUID{0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4, 0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00}

// ── Both Binary-family forms (§5.7.1) ────────────────────────────────────────

func TestBinaryFormsDecodeIdentically(t *testing.T) {
	cases := []struct {
		sub     byte
		payload []byte
		want    snowed.Value
	}{
		{0x00, []byte{0xDE, 0xAD}, snowed.BinaryValue([]byte{0xDE, 0xAD})},
		{0x01, []byte("héllo"), snowed.StringValue("héllo")},
		{0x02, []byte("-3.14"), snowed.DecimalValue("-3.14")},
		{0x03, testUUID[:], snowed.UUIDValue(testUUID)},
	}
	for _, c := range cases {
		for _, tb := range []byte{0x10 + c.sub, 0x90 + c.sub} {
			var got snowed.Value
			mustUnmarshal(t, binaryFamily(tb, c.payload), &got)
			if got.Type != c.want.Type || !bytes.Equal(marshalBare(t, got), marshalBare(t, c.want)) {
				t.Errorf("0x%02X: got %+v, want %+v", tb, got, c.want)
			}
		}
	}

	// Validation is the same in both forms.
	for _, tb := range []byte{0x11, 0x91} {
		var v snowed.Value
		if err := snowed.Unmarshal(binaryFamily(tb, []byte{0xC3}), &v); err == nil {
			t.Errorf("0x%02X: expected invalid UTF-8 error", tb)
		}
	}
	for _, tb := range []byte{0x13, 0x93} {
		var v snowed.Value
		if err := snowed.Unmarshal(binaryFamily(tb, make([]byte, 17)), &v); err == nil {
			t.Errorf("0x%02X: expected UUID length error", tb)
		}
	}
}

func TestBinaryFormsMixedInOneDocument(t *testing.T) {
	data := []byte{0xFE, 0x01, 0x40}
	data = append(data, binaryFamily(0x11, []byte("a"))...)
	data = append(data, binaryFamily(0x91, []byte("b"))...)
	data = append(data, binaryFamily(0x93, testUUID[:])...)
	data = append(data, binaryFamily(0x13, testUUID[:])...)
	data = append(data, 0xFF)
	var v snowed.Value
	mustUnmarshal(t, data, &v)
	if len(v.Array) != 4 || v.Array[0].String != "a" || v.Array[1].String != "b" ||
		v.Array[2].UUID != testUUID || v.Array[3].UUID != testUUID {
		t.Errorf("got %+v", v)
	}
}

type allBinaryKinds struct {
	B  []byte      `snowed:"b"`
	S  string      `snowed:"s"`
	D  string      `snowed:"d,decimal"`
	U  string      `snowed:"u,uuid"`
	N  snowed.UUID `snowed:"n"`
	Ss []string    `snowed:"ss"`
}

func TestTypedDecodeEitherBinaryForm(t *testing.T) {
	want := allBinaryKinds{
		B: []byte{1, 2}, S: "hi", D: "1.5", U: testUUID.String(), N: testUUID, Ss: []string{"x"},
	}
	for _, base := range []byte{0x10, 0x90} {
		obj := []byte{0x80}
		field := func(k string, v []byte) {
			obj = append(obj, byte(len(k)))
			obj = append(obj, k...)
			obj = append(obj, v...)
		}
		field("b", binaryFamily(base+0, []byte{1, 2}))
		field("s", binaryFamily(base+1, []byte("hi")))
		field("d", binaryFamily(base+2, []byte("1.5")))
		field("u", binaryFamily(base+3, testUUID[:]))
		field("n", binaryFamily(base+3, testUUID[:]))
		field("ss", append(append([]byte{0x40}, binaryFamily(base+1, []byte("x"))...), 0xFF))
		obj = append(obj, 0x00)

		var got allBinaryKinds
		mustUnmarshal(t, obj, &got)
		if !bytes.Equal(got.B, want.B) || got.S != want.S || got.D != want.D ||
			got.U != want.U || got.N != want.N || len(got.Ss) != 1 || got.Ss[0] != "x" {
			t.Errorf("base 0x%02X: got %+v", base, got)
		}
	}
}

// ── Encoding targets (§7.4) ──────────────────────────────────────────────────

func TestTarget04DefaultOutput(t *testing.T) {
	assertBytes(t, mustMarshal(t, snowed.StringValue("hi")), "FE 01 91 02 68 69")
	var buf bytes.Buffer
	if err := snowed.NewEncoder(&buf).Encode("hi"); err != nil {
		t.Fatal(err)
	}
	assertBytes(t, buf.Bytes(), "FE 01 91 02 68 69")
	assertBytes(t, marshalWith(t, []byte{0xAB}, snowed.TargetV04, false), "FE 01 90 01 AB")
	assertBytes(t, marshalWith(t, snowed.DecimalValue("1.50"), snowed.TargetV04, false), "FE 01 92 03 31 2E 35")
	assertBytes(t, marshalWith(t, testUUID, snowed.TargetV04, false),
		"FE 01 93 10 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00")

	// 200 bytes need a two-byte varuint length.
	long := mustMarshal(t, bytes.Repeat([]byte{7}, 200))
	if !bytes.Equal(long[:5], []byte{0xFE, 0x01, 0x90, 0xC8, 0x01}) {
		t.Errorf("got % X", long[:5])
	}
}

func TestTarget03Output(t *testing.T) {
	v03 := func(v any) []byte { return marshalWith(t, v, snowed.TargetV03, false) }
	assertBytes(t, v03(snowed.StringValue("hi")), "11 02 00 00 00 00 00 00 00 68 69")
	assertBytes(t, v03([]byte{0xAB}), "10 01 00 00 00 00 00 00 00 AB")
	assertBytes(t, v03(snowed.DecimalValue("1.50")), "12 03 00 00 00 00 00 00 00 31 2E 35")
	assertBytes(t, v03(testUUID),
		"13 10 00 00 00 00 00 00 00 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00")
	assertBytes(t, v03(snowed.Int64Value(1)), "04 01 00 00 00 00 00 00 00")

	// Struct fields, tags and map keys all use the fixed-length form.
	type rec struct {
		D string `snowed:"d,decimal"`
		U string `snowed:"u,uuid"`
	}
	assertBytes(t, v03(rec{D: "2", U: testUUID.String()}),
		"80 01 64 12 01 00 00 00 00 00 00 00 32 "+
			"01 75 13 10 00 00 00 00 00 00 00 55 0E 84 00 E2 9B 41 D4 A7 16 44 66 55 44 00 00 00")
	assertBytes(t, v03(map[string]string{"k": "v"}),
		"41 80 01 6B 11 01 00 00 00 00 00 00 00 6B 01 76 11 01 00 00 00 00 00 00 00 76 00 FF")
	assertBytes(t, v03(snowed.KeyValueArrayValue([]snowed.KeyValuePair{
		{Key: snowed.StringValue("k"), Value: snowed.NullValue()},
	})), "41 80 01 6B 11 01 00 00 00 00 00 00 00 6B 01 76 00 00 FF")

	// Target 0.3 never writes a header, even when not suppressed.
	if b := v03(snowed.NullValue()); !bytes.Equal(b, []byte{0x00}) {
		t.Errorf("got % X", b)
	}

	// The output decodes back.
	var back rec
	mustUnmarshal(t, v03(rec{D: "2", U: testUUID.String()}), &back)
	if back.D != "2" || back.U != testUUID.String() {
		t.Errorf("got %+v", back)
	}
}

func TestSuppressHeader(t *testing.T) {
	assertBytes(t, marshalWith(t, snowed.StringValue("hi"), snowed.TargetV04, true), "91 02 68 69")
	assertBytes(t, marshalWith(t, snowed.StringValue("hi"), snowed.TargetV03, true), "11 02 00 00 00 00 00 00 00 68 69")
	assertBytes(t, marshalWith(t, snowed.StringValue("hi"), snowed.TargetV04, false), "FE 01 91 02 68 69")
}

func TestInvalidTargetRejected(t *testing.T) {
	enc := snowed.NewEncoder(&bytes.Buffer{})
	if err := enc.SetTarget(snowed.Target(2)); err == nil {
		t.Error("SetTarget(2): expected error")
	}
	if err := enc.SetTarget(snowed.Target(255)); err == nil {
		t.Error("SetTarget(255): expected error")
	}
	// A rejected target leaves the previous one in place.
	var buf bytes.Buffer
	enc = snowed.NewEncoder(&buf)
	if err := enc.SetTarget(snowed.TargetV03); err != nil {
		t.Fatal(err)
	}
	if err := enc.SetTarget(snowed.Target(9)); err == nil {
		t.Error("SetTarget(9): expected error")
	}
	if err := enc.Encode("a"); err != nil {
		t.Fatal(err)
	}
	assertBytes(t, buf.Bytes(), "11 01 00 00 00 00 00 00 00 61")

	for _, s := range []string{"", "0.5", "0.2", "0.4.0", "v0.4", "1"} {
		if _, err := snowed.ParseTarget(s); err == nil {
			t.Errorf("ParseTarget(%q): expected error", s)
		}
	}
	for s, want := range map[string]snowed.Target{"0.4": snowed.TargetV04, "0.3": snowed.TargetV03} {
		got, err := snowed.ParseTarget(s)
		if err != nil || got != want || got.String() != s {
			t.Errorf("ParseTarget(%q) = %v, %v", s, got, err)
		}
	}
	var zero snowed.Target
	if zero != snowed.TargetV04 {
		t.Error("zero Target should be 0.4")
	}
}

// ── Reserved bytes and the Document Header (§4.5, §7.3) ──────────────────────

// valueContexts places the bytes v, starting with a type byte, everywhere a
// value is expected.
func valueContexts(v []byte) map[string][]byte {
	cat := func(parts ...[]byte) []byte { return bytes.Join(parts, nil) }
	return map[string][]byte{
		"root":           v,
		"after header":   cat([]byte{0xFE, 0x01}, v),
		"array element":  cat([]byte{0x40}, v, []byte{0xFF}),
		"object value":   cat([]byte{0x80, 0x01, 'a'}, v, []byte{0x00}),
		"kvarray key":    cat([]byte{0x41, 0x80, 0x01, 'k'}, v, []byte{0x01, 'v', 0x00, 0x00, 0xFF}),
		"kvarray value":  cat([]byte{0x41, 0x80, 0x01, 'k', 0x00, 0x01, 'v'}, v, []byte{0x00, 0xFF}),
		"kvarray elem":   cat([]byte{0x41}, v, []byte{0xFF}),
		"deep in header": cat([]byte{0xFE, 0x01, 0x40, 0x40}, v, []byte{0xFF, 0xFF}),
	}
}

type onlyA struct {
	A int `snowed:"a"`
}

func TestReservedAndVectorElementBytesRejected(t *testing.T) {
	for _, tb := range []byte{0xB0, 0xC0, 0xDF, 0xE0, 0xE8, 0xEF, 0xF0, 0xFD} {
		// A plausible payload after the byte, so the failure is the byte.
		for ctx, data := range valueContexts([]byte{tb, 0x00}) {
			var v snowed.Value
			if err := snowed.Unmarshal(data, &v); err == nil {
				t.Errorf("0x%02X in %s: expected error, got %+v", tb, ctx, v)
			}
			if err := snowed.NewDecoder(bytes.NewReader(data)).Decode(&v); err == nil {
				t.Errorf("0x%02X in %s (stream): expected error", tb, ctx)
			}
		}
		// A typed decoder skipping an unknown field still rejects it.
		data := []byte{0x80, 0x01, 'a', 0x04, 1, 0, 0, 0, 0, 0, 0, 0, 0x02, 'z', 'z', tb, 0x00, 0x00}
		var s onlyA
		if err := snowed.Unmarshal(data, &s); err == nil {
			t.Errorf("0x%02X in unknown field: expected error", tb)
		}
	}
}

func TestDocumentHeaderOnlyAtRoot(t *testing.T) {
	for ctx, data := range valueContexts([]byte{0xFE, 0x01, 0x00}) {
		if ctx == "root" {
			continue
		}
		var v snowed.Value
		if err := snowed.Unmarshal(data, &v); err == nil {
			t.Errorf("header in %s: expected error, got %+v", ctx, v)
		}
	}
	// A typed decoder skipping an unknown field.
	var s onlyA
	if err := snowed.Unmarshal([]byte{0x80, 0x01, 'z', 0xFE, 0x01, 0x00, 0x00}, &s); err == nil {
		t.Error("header in unknown field: expected error")
	}

	for name, data := range map[string][]byte{
		"header only":           {0xFE, 0x01},
		"header, no revision":   {0xFE},
		"truncated revision":    {0xFE, 0x80},
		"non-minimal revision":  {0xFE, 0x81, 0x00, 0x00},
		"overflowing revision":  {0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02, 0x00},
		"two headers":           {0xFE, 0x01, 0xFE, 0x01, 0x00},
		"trailing after root":   {0xFE, 0x01, 0x00, 0x00},
		"trailing header":       {0x00, 0xFE, 0x01},
		"header then sentinel":  {0xFE, 0x01, 0xFF},
		"header then truncated": {0xFE, 0x01, 0x04, 0x01},
	} {
		var v snowed.Value
		if err := snowed.Unmarshal(data, &v); err == nil {
			t.Errorf("%s: expected error, got %+v", name, v)
		}
	}
}

func TestHeaderRevisionsAccepted(t *testing.T) {
	for _, c := range []struct {
		rev    uint64
		header []byte
	}{
		{0, []byte{0xFE, 0x00}},
		{1, []byte{0xFE, 0x01}},
		{2, []byte{0xFE, 0x02}},
		{127, []byte{0xFE, 0x7F}},
		{128, []byte{0xFE, 0x80, 0x01}},
		{1 << 63, append([]byte{0xFE}, binary.AppendUvarint(nil, 1<<63)...)},
	} {
		data := append(append([]byte{}, c.header...), binaryFamily(0x91, []byte("x"))...)
		var v snowed.Value
		mustUnmarshal(t, data, &v)
		if v.String != "x" {
			t.Errorf("revision %d: got %+v", c.rev, v)
		}
		var s string
		mustUnmarshal(t, data, &s)

		dec := snowed.NewDecoder(bytes.NewReader(data))
		if err := dec.Decode(&v); err != nil {
			t.Fatalf("revision %d: %v", c.rev, err)
		}
		if rev, ok := dec.HeaderRevision(); !ok || rev != c.rev {
			t.Errorf("HeaderRevision = %d, %v; want %d, true", rev, ok, c.rev)
		}
	}

	dec := snowed.NewDecoder(bytes.NewReader([]byte{0x00}))
	var v snowed.Value
	if err := dec.Decode(&v); err != nil {
		t.Fatal(err)
	}
	if _, ok := dec.HeaderRevision(); ok {
		t.Error("HeaderRevision: want no header")
	}
}

func TestHighKeyLengthsStillDecode(t *testing.T) {
	for _, n := range []int{0x90, 0x94, 0xAF, 0xB0, 0xC0, 0xE0, 0xFE, 0xFF} {
		key := strings.Repeat("k", n)
		data := []byte{0xFE, 0x01, 0x80, byte(n)}
		data = append(data, key...)
		data = append(data, 0x03, 0x00)
		var v snowed.Value
		mustUnmarshal(t, data, &v)
		if !v.Object[key].Bool {
			t.Errorf("key length 0x%02X: got %+v", n, v)
		}
		dec := snowed.NewDecoder(iotest.OneByteReader(bytes.NewReader(data)))
		if err := dec.Decode(&v); err != nil || !v.Object[key].Bool {
			t.Errorf("key length 0x%02X (stream): %v", n, err)
		}
	}
}

// ── One header per document ──────────────────────────────────────────────────

// bareMarshaler builds its output with an Encoder that suppresses the header.
type bareMarshaler struct{ s string }

func (m bareMarshaler) MarshalSnowed() ([]byte, error) {
	var buf bytes.Buffer
	enc := snowed.NewEncoder(&buf)
	enc.SetSuppressHeader(true)
	err := enc.Encode(map[string]string{"s": m.s})
	return buf.Bytes(), err
}

// headerMarshaler calls Marshal, whose output starts with a header.
type headerMarshaler struct{}

func (headerMarshaler) MarshalSnowed() ([]byte, error) { return snowed.Marshal("x") }

type nestedEncodePaths struct {
	M  map[string][]string       `snowed:"m"`
	K  map[[1]string]int         `snowed:"k"`
	C  bareMarshaler             `snowed:"c"`
	Cs []bareMarshaler           `snowed:"cs"`
	V  snowed.Value              `snowed:"v"`
	T  time.Time                 `snowed:"t"`
	KV map[snowed.UUID][]byte    `snowed:"kv"`
	N  map[string]map[string]int `snowed:"n"`
}

func TestNoDuplicateHeaderFromNestedEncodes(t *testing.T) {
	v := nestedEncodePaths{
		M:  map[string][]string{"a": {"b"}},
		K:  map[[1]string]int{{"z"}: 1},
		C:  bareMarshaler{"c"},
		Cs: []bareMarshaler{{"d"}, {"e"}},
		V:  snowed.KeyValueArrayValue([]snowed.KeyValuePair{{Key: snowed.StringValue("q"), Value: snowed.StringValue("r")}}),
		T:  time.UnixMilli(0),
		KV: map[snowed.UUID][]byte{testUUID: {1}},
		N:  map[string]map[string]int{"x": {"y": 1}},
	}
	got := mustMarshal(t, v)
	want := append([]byte{0xFE, 0x01}, marshalBare(t, v)...)
	if !bytes.Equal(got, want) {
		t.Fatalf("got  % X\nwant % X", got, want)
	}
	// The bare encoding has no 0xFE in value position: it decodes, and a
	// strict re-check through a Marshaler accepts it.
	var back snowed.Value
	mustUnmarshal(t, got, &back)
	if c := back.Object["c"]; c.Type != snowed.TypeKeyValueArray || c.Pairs[0].Value.String != "c" {
		t.Errorf("got %+v", c)
	}
	mustMarshal(t, rawMarshaler{marshalBare(t, v)})
}

func TestMarshalerHeaderRejected(t *testing.T) {
	_, err := snowed.Marshal([]any{headerMarshaler{}})
	if err == nil || !strings.Contains(err.Error(), "Document Header") {
		t.Errorf("want Document Header error, got %v", err)
	}
	// At the root too: the encoder writes the only header.
	if _, err := snowed.Marshal(headerMarshaler{}); err == nil {
		t.Error("root Marshaler with header: expected error")
	}
	if _, err := snowed.Marshal(rawMarshaler{[]byte{0xFE, 0x01, 0x00}}); err == nil {
		t.Error("raw header: expected error")
	}
}

func TestMarshalerOutputMatchesTarget(t *testing.T) {
	fixed := binaryFamily(0x11, []byte("x"))
	varuint := binaryFamily(0x91, []byte("x"))
	enc03 := func(v any) error {
		enc := snowed.NewEncoder(&bytes.Buffer{})
		_ = enc.SetTarget(snowed.TargetV03)
		return enc.Encode(v)
	}
	if err := enc03(rawMarshaler{fixed}); err != nil {
		t.Errorf("0.3, fixed form: %v", err)
	}
	if err := enc03(rawMarshaler{varuint}); err == nil {
		t.Error("0.3, varuint form: expected error")
	}
	if err := enc03([]rawMarshaler{{append(append([]byte{0x40}, varuint...), 0xFF)}}); err == nil {
		t.Error("0.3, nested varuint form: expected error")
	}
	// 0.4 accepts both forms: every 0.4 reader decodes them.
	mustMarshal(t, rawMarshaler{fixed})
	mustMarshal(t, rawMarshaler{varuint})
}

// bytesUnmarshaler records the bytes it is given.
type bytesUnmarshaler struct{ got []byte }

func (u *bytesUnmarshaler) UnmarshalSnowed(b []byte) error {
	u.got = append([]byte(nil), b...)
	return nil
}

func TestUnmarshalerGetsBareValue(t *testing.T) {
	var u struct {
		U bytesUnmarshaler `snowed:"u"`
	}
	data := append([]byte{0xFE, 0x01, 0x80, 0x01, 'u'}, binaryFamily(0x11, []byte("hi"))...)
	data = append(data, 0x00)
	mustUnmarshal(t, data, &u)
	assertBytes(t, u.U.got, "91 02 68 69")

	var root bytesUnmarshaler
	mustUnmarshal(t, []byte{0xFE, 0x01, 0x03}, &root)
	assertBytes(t, root.got, "03")
}

// ── Streaming (§7.1) ─────────────────────────────────────────────────────────

func TestStreamHeaderPerValue(t *testing.T) {
	var buf bytes.Buffer
	enc := snowed.NewEncoder(&buf)
	for _, s := range []string{"a", "b", "c"} {
		if err := enc.Encode(s); err != nil {
			t.Fatal(err)
		}
	}
	assertBytes(t, buf.Bytes(), "FE 01 91 01 61 FE 01 91 01 62 FE 01 91 01 63")

	// Append a headerless value and a 0.3 value.
	buf.Write([]byte{0x03})
	buf.Write(binaryFamily(0x11, []byte("d")))
	buf.Write([]byte{0xFE, 0x05, 0x00})

	type want struct {
		v   string
		rev uint64
		hdr bool
	}
	wants := []want{{"a", 1, true}, {"b", 1, true}, {"c", 1, true}, {"true", 0, false}, {"d", 0, false}, {"null", 5, true}}
	readers := map[string]func([]byte) io.Reader{
		"bytes.Reader": func(b []byte) io.Reader { return bytes.NewReader(b) },
		"one byte":     func(b []byte) io.Reader { return iotest.OneByteReader(bytes.NewReader(b)) },
		"half":         func(b []byte) io.Reader { return iotest.HalfReader(bytes.NewReader(b)) },
	}
	for name, mk := range readers {
		dec := snowed.NewDecoder(mk(buf.Bytes()))
		for i, w := range wants {
			var v snowed.Value
			if err := dec.Decode(&v); err != nil {
				t.Fatalf("%s: value %d: %v", name, i, err)
			}
			got := v.String
			switch v.Type {
			case snowed.TypeBool:
				got = "true"
			case snowed.TypeNull:
				got = "null"
			}
			rev, hdr := dec.HeaderRevision()
			if got != w.v || rev != w.rev || hdr != w.hdr {
				t.Errorf("%s: value %d = %q (rev %d, %v), want %+v", name, i, got, rev, hdr, w)
			}
		}
		var v snowed.Value
		if err := dec.Decode(&v); err != io.EOF {
			t.Errorf("%s: at end: got %v, want io.EOF", name, err)
		}
	}
}

// failAfter fails any read: the decoder must not read past the root value.
type failAfter struct{}

func (failAfter) Read([]byte) (int, error) { return 0, errors.New("read past the root value") }

func TestStreamDoesNotReadPastRoot(t *testing.T) {
	docs := [][]byte{
		{0xFE, 0x01, 0x00},
		mustMarshal(t, map[string][]string{"a": {"b", "c"}}),
		marshalWith(t, allBinaryKinds{B: []byte{1}, S: "s", D: "1", U: testUUID.String()}, snowed.TargetV03, false),
		mustMarshal(t, allBinaryKinds{B: bytes.Repeat([]byte{9}, 40000), S: "s", D: "1", U: testUUID.String()}),
		{0x80, 0xFE, 0x81, 0x00},
	}
	docs[4] = append(append(docs[4][:2], bytes.Repeat([]byte{'k'}, 0xFE)...), 0x03, 0x00)
	for i, doc := range docs {
		for _, src := range []io.Reader{
			io.MultiReader(bytes.NewReader(doc), failAfter{}),
			iotest.OneByteReader(io.MultiReader(bytes.NewReader(doc), failAfter{})),
		} {
			var v snowed.Value
			if err := snowed.NewDecoder(src).Decode(&v); err != nil {
				t.Errorf("doc %d: %v", i, err)
			}
		}
	}

	// The bytes after the value stay in the reader.
	r := bytes.NewReader([]byte{0xFE, 0x01, 0x40, 0x03, 0xFF, 0xAA, 0xBB})
	var v snowed.Value
	if err := snowed.NewDecoder(r).Decode(&v); err != nil {
		t.Fatal(err)
	}
	if rest, _ := io.ReadAll(r); !bytes.Equal(rest, []byte{0xAA, 0xBB}) {
		t.Errorf("left % X, want AA BB", rest)
	}
}

func TestStreamErrors(t *testing.T) {
	for name, data := range map[string][]byte{
		"header only":       {0xFE, 0x01},
		"two headers":       {0xFE, 0x01, 0xFE, 0x01, 0x00},
		"truncated":         {0xFE, 0x01, 0x91, 0x05, 'a'},
		"truncated fixed":   {0x11, 0x05, 0, 0},
		"bad revision":      {0xFE, 0x81, 0x00, 0x00},
		"reserved nested":   {0x40, 0xC0, 0xFF},
		"header nested":     {0x40, 0xFE, 0x01, 0x00, 0xFF},
		"huge length":       {0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01},
		"huge fixed length": {0x10, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF},
	} {
		var v snowed.Value
		err := snowed.NewDecoder(bytes.NewReader(data)).Decode(&v)
		if err == nil || err == io.EOF {
			t.Errorf("%s: got %v, want a decode error", name, err)
		}
	}

	// Depth is limited while streaming too.
	dec := snowed.NewDecoder(bytes.NewReader(nestedArrays(65, 0x00)))
	var v snowed.Value
	if err := dec.Decode(&v); err == nil {
		t.Error("expected depth error")
	}
}
