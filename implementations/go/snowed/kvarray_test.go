package snowed_test

import (
	"bytes"
	"math"
	"strings"
	"testing"

	"snowed/snowed"
)

// ── Key-Value Array (§5.11.1) ────────────────────────────────────────────────

// The spec's example: {1: "one", 2: "two"} with Int64 keys.
const specKVArrayHex = "41 " +
	"80 01 6B 04 01 00 00 00 00 00 00 00 01 76 11 03 00 00 00 00 00 00 00 6F 6E 65 00 " +
	"80 01 6B 04 02 00 00 00 00 00 00 00 01 76 11 03 00 00 00 00 00 00 00 74 77 6F 00 " +
	"FF"

func kv(k, v snowed.Value) snowed.KeyValuePair { return snowed.KeyValuePair{Key: k, Value: v} }

func kvBytes(t *testing.T, pairs ...snowed.KeyValuePair) []byte {
	t.Helper()
	return mustMarshal(t, snowed.KeyValueArrayValue(pairs))
}

func TestKVArrayValueRoundTrip(t *testing.T) {
	data := parseHex(t, specKVArrayHex)
	var v snowed.Value
	mustUnmarshal(t, data, &v)
	if v.Type != snowed.TypeKeyValueArray || len(v.Pairs) != 2 ||
		v.Pairs[0].Key.Int64 != 1 || v.Pairs[0].Value.String != "one" ||
		v.Pairs[1].Key.Int64 != 2 || v.Pairs[1].Value.String != "two" {
		t.Fatalf("decoded %+v", v)
	}
	assertBytes(t, mustMarshal(t, v), specKVArrayHex)

	// Pair order is kept on encode, not sorted.
	rev := snowed.KeyValueArrayValue([]snowed.KeyValuePair{v.Pairs[1], v.Pairs[0]})
	var back snowed.Value
	mustUnmarshal(t, mustMarshal(t, rev), &back)
	if back.Pairs[0].Key.Int64 != 2 || back.Pairs[1].Key.Int64 != 1 {
		t.Errorf("order not kept: %+v", back)
	}

	assertBytes(t, mustMarshal(t, snowed.KeyValueArrayValue(nil)), "41 FF")
}

func TestKVArrayValueEncodeDuplicateKeyErrors(t *testing.T) {
	for name, pairs := range map[string][]snowed.KeyValuePair{
		"int":     {kv(snowed.Int64Value(1), snowed.NullValue()), kv(snowed.Int64Value(1), snowed.NullValue())},
		"decimal": {kv(snowed.DecimalValue("1.50"), snowed.NullValue()), kv(snowed.DecimalValue("1.5"), snowed.NullValue())},
		"object NFC": {
			kv(snowed.ObjectValue(map[string]snowed.Value{keyNFC: snowed.NullValue()}), snowed.NullValue()),
			kv(snowed.ObjectValue(map[string]snowed.Value{keyNFD: snowed.NullValue()}), snowed.NullValue()),
		},
	} {
		if _, err := snowed.Marshal(snowed.KeyValueArrayValue(pairs)); err == nil {
			t.Errorf("%s: expected duplicate key error", name)
		}
	}
	// Different types and different float bit patterns are distinct keys.
	mustMarshal(t, snowed.KeyValueArrayValue([]snowed.KeyValuePair{
		kv(snowed.Int64Value(1), snowed.NullValue()),
		kv(snowed.StringValue("1"), snowed.NullValue()),
		kv(snowed.Float64Value(0), snowed.NullValue()),
		kv(snowed.Float64Value(math.Copysign(0, -1)), snowed.NullValue()),
	}))
}

func TestKVArrayDepth(t *testing.T) {
	// A Key-Value Array plus its pair Object are two levels: 63 + 2 > 64.
	inner := kvBytes(t, kv(snowed.Int64Value(1), snowed.Int64Value(2)))
	data := append(bytes.Repeat([]byte{0x40}, 62), inner...)
	data = append(data, bytes.Repeat([]byte{0xFF}, 62)...)
	var v snowed.Value
	mustUnmarshal(t, data, &v) // 62 + 2 = 64

	data = append([]byte{0x40}, append(data, 0xFF)...)
	if err := snowed.Unmarshal(data, &v); err == nil {
		t.Error("expected depth error at 65")
	}

	enc := snowed.NewEncoder(&bytes.Buffer{})
	enc.SetMaxDepth(2)
	if err := enc.Encode(map[int]int{1: 2}); err != nil {
		t.Errorf("map at max depth 2: %v", err)
	}
	if err := enc.Encode(map[int][]int{1: {2}}); err == nil {
		t.Error("expected encode depth error for a slice inside a map with max 2")
	}
	if err := enc.Encode(map[[1]int]int{{1}: 2}); err == nil {
		t.Error("expected encode depth error for an array key with max 2")
	}
}

// ── Typed maps ───────────────────────────────────────────────────────────────

func TestMapWrittenAsKVArray(t *testing.T) {
	assertBytes(t, mustMarshal(t, map[int64]string{2: "two", 1: "one"}), specKVArrayHex)
	assertBytes(t, mustMarshal(t, map[string]int{}), "41 FF")

	// String keys are values: not normalized, no 255-byte limit.
	long := strings.Repeat("x", 300)
	b := mustMarshal(t, map[string]int{keyNFD: 1, long: 2})
	var v snowed.Value
	mustUnmarshal(t, b, &v)
	if v.Type != snowed.TypeKeyValueArray || len(v.Pairs) != 2 {
		t.Fatalf("got %+v", v)
	}
	keys := map[string]bool{v.Pairs[0].Key.String: true, v.Pairs[1].Key.String: true}
	if !keys[keyNFD] || !keys[long] {
		t.Errorf("keys changed: %v", keys)
	}

	// NFC and NFD forms are two different map keys.
	var m map[string]int
	mustUnmarshal(t, mustMarshal(t, map[string]int{keyNFC: 1, keyNFD: 2}), &m)
	if len(m) != 2 || m[keyNFC] != 1 || m[keyNFD] != 2 {
		t.Errorf("got %v", m)
	}
}

func TestMapEncodingDeterministic(t *testing.T) {
	m := map[int]string{}
	for i := range 100 {
		m[i*7919-300] = "v"
	}
	first := mustMarshal(t, m)
	for range 20 {
		if !bytes.Equal(mustMarshal(t, m), first) {
			t.Fatal("map encoding is not deterministic")
		}
	}
}

func TestMapKeysThatEncodeEquallyError(t *testing.T) {
	if _, err := snowed.Marshal(map[any]int{int(1): 1, int64(1): 2}); err == nil {
		t.Error("expected error: int(1) and int64(1) both encode as Int64 1")
	}
}

type color int

const (
	red color = iota
	green
)

type point struct {
	X int `snowed:"x"`
	Y int `snowed:"y"`
}

func TestTypedMapRoundTrips(t *testing.T) {
	t.Run("string", func(t *testing.T) {
		in := map[string]int{"a": 1, "b": 2, "": 3}
		var out map[string]int
		mustUnmarshal(t, mustMarshal(t, in), &out)
		if len(out) != 3 || out["a"] != 1 || out["b"] != 2 || out[""] != 3 {
			t.Errorf("got %v", out)
		}
	})
	t.Run("int", func(t *testing.T) {
		in := map[int]string{-1: "neg", 0: "zero", 1 << 40: "big"}
		var out map[int]string
		mustUnmarshal(t, mustMarshal(t, in), &out)
		if len(out) != 3 || out[-1] != "neg" || out[0] != "zero" || out[1<<40] != "big" {
			t.Errorf("got %v", out)
		}
	})
	t.Run("enum", func(t *testing.T) {
		in := map[color]bool{red: true, green: false}
		var out map[color]bool
		mustUnmarshal(t, mustMarshal(t, in), &out)
		if len(out) != 2 || !out[red] || out[green] {
			t.Errorf("got %v", out)
		}
	})
	t.Run("uuid", func(t *testing.T) {
		u1 := snowed.UUID{0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4, 0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00}
		u2 := snowed.UUID{1}
		in := map[snowed.UUID]string{u1: "a", u2: "b"}
		b := mustMarshal(t, in)
		var v snowed.Value
		mustUnmarshal(t, b, &v)
		if v.Pairs[0].Key.Type != snowed.TypeUUID {
			t.Errorf("key type %v", v.Pairs[0].Key.Type)
		}
		var out map[snowed.UUID]string
		mustUnmarshal(t, b, &out)
		if len(out) != 2 || out[u1] != "a" || out[u2] != "b" {
			t.Errorf("got %v", out)
		}
	})
	t.Run("struct", func(t *testing.T) {
		in := map[point]string{{1, 2}: "a", {3, 4}: "b"}
		b := mustMarshal(t, in)
		var v snowed.Value
		mustUnmarshal(t, b, &v)
		if v.Pairs[0].Key.Type != snowed.TypeObject {
			t.Errorf("key type %v", v.Pairs[0].Key.Type)
		}
		var out map[point]string
		mustUnmarshal(t, b, &out)
		if len(out) != 2 || out[point{1, 2}] != "a" || out[point{3, 4}] != "b" {
			t.Errorf("got %v", out)
		}
	})
	t.Run("nested in struct", func(t *testing.T) {
		type holder struct {
			M map[int]map[string]int `snowed:"m"`
		}
		in := holder{M: map[int]map[string]int{1: {"a": 1}, 2: {}}}
		var out holder
		mustUnmarshal(t, mustMarshal(t, in), &out)
		if len(out.M) != 2 || out.M[1]["a"] != 1 || out.M[2] == nil {
			t.Errorf("got %+v", out)
		}
	})
}

func TestMapDecodeFromObject(t *testing.T) {
	var m map[string]int
	mustUnmarshal(t, objectBytes("a", "b"), &m)
	if len(m) != 2 || m["a"] != 1 || m["b"] != 2 {
		t.Errorf("got %v", m)
	}

	// An empty Object is an empty map of any key type.
	var mi map[int]string
	mustUnmarshal(t, parseHex(t, "80 00"), &mi)
	if mi == nil || len(mi) != 0 {
		t.Errorf("empty Object into map[int]string: got %#v", mi)
	}
	var mp map[point]int
	mustUnmarshal(t, parseHex(t, "80 00"), &mp)
	if mp == nil || len(mp) != 0 {
		t.Errorf("empty Object into map[point]int: got %#v", mp)
	}

	// Object keys are Strings, which don't decode into int keys.
	if err := snowed.Unmarshal(objectBytes("1"), &mi); err == nil {
		t.Error("expected error decoding String object key into int map key")
	}
}

func TestTypedMapDuplicateByGoEquality(t *testing.T) {
	// 0.0 and -0.0 are distinct on the wire but equal as Go map keys.
	data := kvBytes(t,
		kv(snowed.Float64Value(0), snowed.Int64Value(1)),
		kv(snowed.Float64Value(math.Copysign(0, -1)), snowed.Int64Value(2)))
	var v snowed.Value
	mustUnmarshal(t, data, &v)
	var m map[float64]int
	if err := snowed.Unmarshal(data, &m); err == nil {
		t.Errorf("expected duplicate key error, got %v", m)
	}

	// Int64 1 and UInt64 1 are different Snowed keys, the same int.
	data = kvBytes(t,
		kv(snowed.Int64Value(1), snowed.Int64Value(1)),
		kv(snowed.UInt64Value(1), snowed.Int64Value(2)))
	var mi map[int]int
	if err := snowed.Unmarshal(data, &mi); err == nil {
		t.Errorf("expected duplicate key error, got %v", mi)
	}
}

func TestTypedMapDecodeMalformedErrors(t *testing.T) {
	for name, hex := range map[string]string{
		"element not object": "41 04 01 00 00 00 00 00 00 00 FF",
		"missing v":          "41 80 01 6B 04 01 00 00 00 00 00 00 00 00 FF",
		"extra key":          "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 76 04 02 00 00 00 00 00 00 00 01 78 04 03 00 00 00 00 00 00 00 00 FF",
		"k twice":            "41 80 01 6B 04 01 00 00 00 00 00 00 00 01 6B 04 01 00 00 00 00 00 00 00 01 76 04 02 00 00 00 00 00 00 00 00 FF",
	} {
		var m map[int]int
		if err := snowed.Unmarshal(parseHex(t, hex), &m); err == nil {
			t.Errorf("%s: expected error, got %v", name, m)
		}
	}
}

// ── Records from Key-Value Arrays ────────────────────────────────────────────

func TestStructDecodeFromStringKeyedKVArray(t *testing.T) {
	data := mustMarshal(t, map[string]int{"x": 1, "y": 2, "z": 3})
	var p point
	mustUnmarshal(t, data, &p)
	if p != (point{1, 2}) {
		t.Errorf("got %+v", p)
	}

	// NFD key matches an NFC field name.
	var s nfcStruct
	mustUnmarshal(t, kvBytes(t, kv(snowed.StringValue(keyNFD), snowed.Int64Value(7))), &s)
	if s.E != 7 {
		t.Errorf("NFD key didn't match NFC field: %+v", s)
	}
}

func TestStructDecodeFromKVArrayErrors(t *testing.T) {
	// Two keys equal after NFC.
	data := kvBytes(t,
		kv(snowed.StringValue(keyNFC), snowed.Int64Value(1)),
		kv(snowed.StringValue(keyNFD), snowed.Int64Value(2)))
	var v snowed.Value
	mustUnmarshal(t, data, &v) // distinct as map keys
	var s nfcStruct
	if err := snowed.Unmarshal(data, &s); err == nil {
		t.Error("expected NFC collision error")
	}

	// A non-String key.
	data = kvBytes(t,
		kv(snowed.StringValue("x"), snowed.Int64Value(1)),
		kv(snowed.Int64Value(1), snowed.Int64Value(2)))
	var p point
	if err := snowed.Unmarshal(data, &p); err == nil {
		t.Error("expected error for non-String record key")
	}
}

// ── Marshaler output checks ──────────────────────────────────────────────────

func TestMarshalerKVArrayOutputChecked(t *testing.T) {
	ok := kvBytes(t, kv(snowed.Int64Value(1), snowed.Int64Value(2)))
	mustMarshal(t, []rawMarshaler{{ok}})
	for name, hex := range map[string]string{
		"v before k": "41 80 01 76 04 09 00 00 00 00 00 00 00 01 6B 04 01 00 00 00 00 00 00 00 00 FF",
		"duplicate":  "41 80 01 6B 00 01 76 00 00 80 01 6B 00 01 76 00 00 FF",
	} {
		if _, err := snowed.Marshal([]rawMarshaler{{parseHex(t, hex)}}); err == nil {
			t.Errorf("%s: expected error", name)
		}
	}
}
