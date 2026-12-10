package snowed

import (
	"bytes"
	"testing"
)

// Internal tests for the varuint (unsigned LEB128) length helpers (§3.3).

var varuintCases = []struct {
	v uint64
	b []byte
}{
	{0, []byte{0x00}},
	{5, []byte{0x05}},
	{127, []byte{0x7F}},
	{128, []byte{0x80, 0x01}},
	{300, []byte{0xAC, 0x02}},
	{16383, []byte{0xFF, 0x7F}},
	{16384, []byte{0x80, 0x80, 0x01}},
	{1<<63 - 1, []byte{0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F}},
	{1 << 63, []byte{0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01}},
	{^uint64(0), []byte{0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01}},
}

func TestWriteVaruint(t *testing.T) {
	for _, c := range varuintCases {
		var buf bytes.Buffer
		if err := writeVaruint(&buf, c.v); err != nil {
			t.Fatalf("writeVaruint(%d): %v", c.v, err)
		}
		if !bytes.Equal(buf.Bytes(), c.b) {
			t.Errorf("writeVaruint(%d) = % X, want % X", c.v, buf.Bytes(), c.b)
		}
	}
}

func TestParseVaruint(t *testing.T) {
	for _, c := range varuintCases {
		// Trailing bytes after the varuint must not be consumed.
		in := append(append([]byte(nil), c.b...), 0xAA, 0xBB)
		v, n, err := parseVaruint(in)
		if err != nil {
			t.Fatalf("parseVaruint(% X): %v", c.b, err)
		}
		if v != c.v || n != len(c.b) {
			t.Errorf("parseVaruint(% X) = %d, %d bytes; want %d, %d bytes", c.b, v, n, c.v, len(c.b))
		}
	}
}

func TestParseVaruintRejects(t *testing.T) {
	cases := map[string][]byte{
		"empty input":                  {},
		"truncated after continuation": {0x80},
		"truncated multi-byte":         {0xFF, 0xFF},
		"non-minimal 5":                {0x85, 0x00},
		"non-minimal 0":                {0x80, 0x00},
		"non-minimal 0 three bytes":    {0x80, 0x80, 0x00},
		"non-minimal 16 (UUID pad)":    {0x90, 0x00},
		"non-minimal 10 bytes":         {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x00},
		"10th byte 0x02":               {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02},
		"10th byte 0x7F":               {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F},
		"10th byte has continuation":   {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x00},
		"11 bytes":                     {0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01},
		"truncated at 10 bytes":        {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF},
	}
	for name, in := range cases {
		if v, n, err := parseVaruint(in); err == nil {
			t.Errorf("%s: parseVaruint(% X) = %d, %d bytes; want error", name, in, v, n)
		}
	}
}

// End-to-end: the varuint Binary family (0x90–0xAF) uses the varuint length.
func TestDecodeVaruintLengths(t *testing.T) {
	payload := bytes.Repeat([]byte{0x5A}, 200)
	data := append([]byte{0x90, 0xC8, 0x01}, payload...)
	r := newReader(data)
	v, err := decodeValue(r)
	if err != nil {
		t.Fatal(err)
	}
	if v.Type != TypeBinary || !bytes.Equal(v.Binary, payload) || r.remaining() != 0 {
		t.Errorf("decoded %v (%d remaining)", v.Type, r.remaining())
	}

	reject := map[string][]byte{
		"non-minimal string length":   {0x91, 0x85, 0x00, 'h', 'e', 'l', 'l', 'o'},
		"padded UUID length":          append([]byte{0x93, 0x90, 0x00}, make([]byte, 16)...),
		"UUID length 15":              append([]byte{0x93, 0x0F}, make([]byte, 15)...),
		"UUID length 17":              append([]byte{0x93, 0x11}, make([]byte, 17)...),
		"truncated length":            {0x90, 0x80},
		"overflowing length":          {0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02},
		"max length, no payload":      {0x90, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01},
		"length exceeds input":        {0x90, 0x05, 0x01, 0x02},
		"unknown subtype non-minimal": {0x95, 0x81, 0x00, 0x01},
		"vector non-minimal":          {0x94, 0x81, 0x00, 0x01},
		"fixed UUID length 15":        append([]byte{0x13, 0x0F, 0, 0, 0, 0, 0, 0, 0}, make([]byte, 15)...),
		"fixed length truncated":      {0x10, 0x01, 0x00, 0x00},
		"fixed length exceeds input":  {0x10, 0x05, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x02},
	}
	for name, in := range reject {
		if _, err := decodeValue(newReader(in)); err == nil {
			t.Errorf("%s: expected decode error for % X", name, in)
		}
	}
}
