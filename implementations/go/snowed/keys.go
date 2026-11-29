package snowed

import (
	"fmt"
	"sort"

	"golang.org/x/text/unicode/norm"
)

// normalizeKey returns key in Unicode Normalization Form C (§6.1).
// Pure-ASCII keys are already NFC and are returned unchanged without
// consulting the normalization tables.
func normalizeKey(key string) string {
	for i := 0; i < len(key); i++ {
		if key[i] >= 0x80 {
			return norm.NFC.String(key)
		}
	}
	return key
}

// encodeKey is one object key ready to write: the NFC form plus the key as
// the caller supplied it, for error messages.
type encodeKey struct {
	nfc string
	raw string
}

// normalizeEncodeKeys converts each key to NFC, validates the normalized
// length (1–255 UTF-8 bytes, §6), rejects keys that are equal after
// normalization (§6.1), and returns them sorted by normalized form. kind
// names the key's source in error messages ("object", "map" or "field").
func normalizeEncodeKeys(raw []string, kind string) ([]encodeKey, error) {
	keys := make([]encodeKey, len(raw))
	seen := make(map[string]string, len(raw))
	for i, k := range raw {
		n := normalizeKey(k)
		if len(n) == 0 {
			return nil, &marshalError{kind + " key must not be empty"}
		}
		if len(n) > 255 {
			return nil, &marshalError{fmt.Sprintf("%s key %q exceeds 255 bytes after NFC normalization", kind, k)}
		}
		if prev, ok := seen[n]; ok {
			if prev == k {
				return nil, &marshalError{fmt.Sprintf("duplicate %s key %q", kind, k)}
			}
			return nil, &marshalError{fmt.Sprintf("%s keys %q and %q are equal after NFC normalization", kind, prev, k)}
		}
		seen[n] = k
		keys[i] = encodeKey{nfc: n, raw: k}
	}
	sort.Slice(keys, func(i, j int) bool { return keys[i].nfc < keys[j].nfc })
	return keys, nil
}

// writeKey writes a key that has already been normalized and length-checked.
func writeKey(w *encodeState, nfc string) error {
	if err := writeByte(w, byte(len(nfc))); err != nil {
		return err
	}
	_, err := w.Write([]byte(nfc))
	return err
}

// canonicalDecimal validates s as a plain-notation decimal (§5.9: optional
// '-', one or more digits, optionally '.' and one or more digits) and returns
// its canonical form: no leading zeros, no trailing fractional zeros, and
// negative zero written as "0". Text such as "NaN", "Infinity", "1e5" or
// "abc" is rejected, since a Decimal is always a finite number.
func canonicalDecimal(s string) (string, error) {
	if !isPlainDecimal([]byte(s)) {
		return "", &marshalError{fmt.Sprintf("invalid decimal %q: must be a finite number in plain notation", s)}
	}
	neg := false
	if s[0] == '-' {
		neg = true
		s = s[1:]
	}
	intPart, frac := s, ""
	for i := 0; i < len(s); i++ {
		if s[i] == '.' {
			intPart, frac = s[:i], s[i+1:]
			break
		}
	}
	for len(intPart) > 1 && intPart[0] == '0' {
		intPart = intPart[1:]
	}
	for len(frac) > 0 && frac[len(frac)-1] == '0' {
		frac = frac[:len(frac)-1]
	}
	out := intPart
	if frac != "" {
		out += "." + frac
	}
	if out == "0" {
		return "0", nil
	}
	if neg {
		out = "-" + out
	}
	return out, nil
}
