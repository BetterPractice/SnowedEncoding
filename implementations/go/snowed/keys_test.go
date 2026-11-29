package snowed_test

import (
	"bytes"
	"strings"
	"testing"

	"snowed/snowed"
)

// ── NFC key normalization (§6.1) ─────────────────────────────────────────────

const (
	keyNFC = "é"  // é, 2 UTF-8 bytes
	keyNFD = "é" // e + combining acute, 3 UTF-8 bytes
)

// objectBytes builds an Object whose entries are raw key bytes each mapped to
// Int64 values 1, 2, ... in order.
func objectBytes(keys ...string) []byte {
	out := []byte{0x80}
	for i, k := range keys {
		out = append(out, byte(len(k)))
		out = append(out, k...)
		out = append(out, 0x04, byte(i+1), 0, 0, 0, 0, 0, 0, 0)
	}
	return append(out, 0x00)
}

type nfcStruct struct {
	E int `snowed:"é"`
}

type nfdTaggedStruct struct {
	E int `snowed:"é"`
}

func TestDecodeNFDKeyNormalizedToNFC(t *testing.T) {
	data := objectBytes(keyNFD)

	var v snowed.Value
	mustUnmarshal(t, data, &v)
	if got, ok := v.Object[keyNFC]; !ok || got.Int64 != 1 {
		t.Errorf("Value: want NFC key %q = 1, got %+v", keyNFC, v.Object)
	}
	if _, ok := v.Object[keyNFD]; ok {
		t.Error("Value: NFD key exposed unnormalized")
	}

	var m map[string]int
	mustUnmarshal(t, data, &m)
	if m[keyNFC] != 1 || len(m) != 1 {
		t.Errorf("map: want {%q: 1}, got %v", keyNFC, m)
	}

	var s nfcStruct
	mustUnmarshal(t, data, &s)
	if s.E != 1 {
		t.Errorf("struct: NFD wire key didn't match NFC field name, got %+v", s)
	}
}

func TestDecodeNFCKeyMatchesNFDFieldName(t *testing.T) {
	var s nfdTaggedStruct
	mustUnmarshal(t, objectBytes(keyNFC), &s)
	if s.E != 1 {
		t.Errorf("NFC wire key didn't match NFD-declared field name, got %+v", s)
	}
}

func TestDecodeNormalizationCollisionErrors(t *testing.T) {
	for _, data := range [][]byte{
		objectBytes(keyNFC, keyNFD),
		objectBytes(keyNFD, keyNFC),
		objectBytes("a", keyNFC, "b", keyNFD),
		objectBytes(keyNFD, keyNFD, keyNFC), // raw duplicate first, then collision
	} {
		var v snowed.Value
		if err := snowed.Unmarshal(data, &v); err == nil {
			t.Errorf("Value: expected collision error for %X", data)
		}
		var m map[string]int
		if err := snowed.Unmarshal(data, &m); err == nil {
			t.Errorf("map: expected collision error for %X", data)
		}
		var s nfcStruct
		if err := snowed.Unmarshal(data, &s); err == nil {
			t.Errorf("struct: expected collision error for %X", data)
		}
	}
}

func TestDecodeCollisionScopedPerObject(t *testing.T) {
	// NFC key in the outer object, NFD key in a nested object: no collision.
	data := []byte{0x80, 2}
	data = append(data, keyNFC...)
	data = append(data, objectBytes(keyNFD)...)
	data = append(data, 0x00)
	var v snowed.Value
	mustUnmarshal(t, data, &v)
	if v.Object[keyNFC].Object[keyNFC].Int64 != 1 {
		t.Errorf("got %+v", v)
	}
}

func TestDecodeRawDuplicateKeysLastWins(t *testing.T) {
	for _, k := range []string{"a", keyNFC, keyNFD} {
		var m map[string]int
		mustUnmarshal(t, objectBytes(k, k), &m)
		if len(m) != 1 || m[snowedNFC(k)] != 2 {
			t.Errorf("key %q: want last occurrence (2), got %v", k, m)
		}
	}
}

func snowedNFC(k string) string {
	if k == keyNFD {
		return keyNFC
	}
	return k
}

func TestEncodeNFDKeyWrittenAsNFC(t *testing.T) {
	want := objectBytes(keyNFC)
	if got := mustMarshal(t, map[string]int{keyNFD: 1}); !bytes.Equal(got, want) {
		t.Errorf("map: got %X, want %X", got, want)
	}
	if got := mustMarshal(t, snowed.ObjectValue(map[string]snowed.Value{keyNFD: snowed.Int64Value(1)})); !bytes.Equal(got, want) {
		t.Errorf("Value: got %X, want %X", got, want)
	}
	if got := mustMarshal(t, nfdTaggedStruct{E: 1}); !bytes.Equal(got, want) {
		t.Errorf("struct: got %X, want %X", got, want)
	}
}

type collidingFields struct {
	A int `snowed:"é"`
	B int `snowed:"é"`
}

type duplicateFields struct {
	A int `snowed:"x"`
	B int `snowed:"x"`
}

func TestEncodeNormalizationCollisionErrors(t *testing.T) {
	if _, err := snowed.Marshal(map[string]int{keyNFC: 1, keyNFD: 2}); err == nil {
		t.Error("map: expected collision error")
	}
	if _, err := snowed.Marshal(snowed.ObjectValue(map[string]snowed.Value{
		keyNFC: snowed.NullValue(), keyNFD: snowed.NullValue(),
	})); err == nil {
		t.Error("Value: expected collision error")
	}
	if _, err := snowed.Marshal(collidingFields{}); err == nil {
		t.Error("struct: expected collision error")
	}
	if _, err := snowed.Marshal(duplicateFields{}); err == nil {
		t.Error("struct: expected duplicate field name error")
	}
}

func TestKeyLengthJudgedOnNFCForm(t *testing.T) {
	// 100 × "e"+U+0301 is 300 bytes, but 200 bytes in NFC: allowed.
	longNFD := strings.Repeat(keyNFD, 100)
	b := mustMarshal(t, map[string]int{longNFD: 1})
	if b[1] != 200 {
		t.Errorf("want 200-byte NFC key, got length byte %d", b[1])
	}

	// U+0958 (DEVANAGARI QA) is a composition exclusion: NFC expands it to
	// U+0915 U+093C, 3 bytes → 6. 50 of them are 150 bytes before NFC, 300
	// after: rejected.
	expanding := strings.Repeat("क़", 50)
	if len(expanding) != 150 {
		t.Fatalf("setup: %d bytes", len(expanding))
	}
	if _, err := snowed.Marshal(map[string]int{expanding: 1}); err == nil {
		t.Error("expected error for key over 255 bytes after NFC")
	}
	if _, err := snowed.Marshal(snowed.ObjectValue(map[string]snowed.Value{expanding: snowed.NullValue()})); err == nil {
		t.Error("Value: expected error for key over 255 bytes after NFC")
	}

	// Decoding the 150-byte wire key is an error too: its NFC form is 300
	// bytes, which could not be encoded again (§6.1).
	var m map[string]int
	if err := snowed.Unmarshal(objectBytes(expanding), &m); err == nil {
		t.Errorf("expected decode error for key over 255 bytes after NFC, got %v", m)
	}
}

func TestDecodeKeyOver255BytesAfterNFCErrors(t *testing.T) {
	// 85 × U+0958 is 255 bytes on the wire, 510 after NFC.
	expanding := strings.Repeat("\u0958", 85)
	if len(expanding) != 255 {
		t.Fatalf("setup: %d bytes", len(expanding))
	}
	data := objectBytes(expanding)
	var v snowed.Value
	if err := snowed.Unmarshal(data, &v); err == nil {
		t.Error("Value: expected error")
	}
	var m map[string]int
	if err := snowed.Unmarshal(data, &m); err == nil {
		t.Error("map: expected error")
	}
	var s nfcStruct
	if err := snowed.Unmarshal(data, &s); err == nil {
		t.Error("struct: expected error")
	}

	// 85 × "e"+U+0301 is 255 bytes on the wire, 170 after NFC: fine.
	shrinking := strings.Repeat(keyNFD, 85)
	if len(shrinking) != 255 {
		t.Fatalf("setup: %d bytes", len(shrinking))
	}
	mustUnmarshal(t, objectBytes(shrinking), &m)
	if m[strings.Repeat(keyNFC, 85)] != 1 || len(m) != 1 {
		t.Errorf("want 170-byte NFC key, got %v", m)
	}
}

func TestDecodeStructWithCollidingFieldsErrors(t *testing.T) {
	// The same check as on encode, even when the input has neither key.
	for _, data := range [][]byte{objectBytes(keyNFC), objectBytes("other")} {
		if err := snowed.Unmarshal(data, &collidingFields{}); err == nil {
			t.Errorf("collidingFields: expected error for %X", data)
		}
		if err := snowed.Unmarshal(data, &duplicateFields{}); err == nil {
			t.Errorf("duplicateFields: expected error for %X", data)
		}
	}
}

// ── Decimals (§5.9) ──────────────────────────────────────────────────────────

func TestEncodeDecimalRejectsNonFinite(t *testing.T) {
	type dec struct {
		D string `snowed:"d,decimal"`
	}
	for _, s := range []string{"NaN", "nan", "sNaN", "Infinity", "-Infinity", "inf", "abc", "1e5", "1.", ".5", "+1", "-", "1.2.3", " 1"} {
		if _, err := snowed.Marshal(dec{D: s}); err == nil {
			t.Errorf("tagged field: expected error for %q", s)
		}
		if _, err := snowed.Marshal(snowed.DecimalValue(s)); err == nil {
			t.Errorf("Value: expected error for %q", s)
		}
	}
	if _, err := snowed.Marshal(snowed.DecimalValue("")); err == nil {
		t.Error("Value: expected error for empty decimal")
	}
}

func TestEncodeDecimalWritesCanonicalForm(t *testing.T) {
	type dec struct {
		D string `snowed:"d,decimal"`
	}
	cases := map[string]string{
		"1.50": "1.5", "1.0": "1", "007": "7", "-0": "0", "-0.000": "0",
		"0.50": "0.5", "-00.0100": "-0.01", "0": "0", "-3.14159": "-3.14159",
		"1000000": "1000000",
	}
	for in, want := range cases {
		var v snowed.Value
		mustUnmarshal(t, mustMarshal(t, snowed.DecimalValue(in)), &v)
		if v.Decimal != want {
			t.Errorf("Value %q: wrote %q, want %q", in, v.Decimal, want)
		}
		var out dec
		mustUnmarshal(t, mustMarshal(t, dec{D: in}), &out)
		if out.D != want {
			t.Errorf("tagged %q: wrote %q, want %q", in, out.D, want)
		}
	}
}

func TestDecodeDecimalExact(t *testing.T) {
	type dec struct {
		D string `snowed:"d,decimal"`
	}
	for _, s := range []string{
		"123456789012345678901234567890",                     // 30 digits
		"12345678901234567890123456789012345678901234567890", // 50 digits
		"1" + strings.Repeat("0", 40),
		"-0." + strings.Repeat("0", 40) + "1",
	} {
		var out dec
		mustUnmarshal(t, mustMarshal(t, dec{D: s}), &out)
		if out.D != s {
			t.Errorf("got %q, want %q", out.D, s)
		}
	}
}
