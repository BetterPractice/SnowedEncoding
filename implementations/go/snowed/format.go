package snowed

import "fmt"

// Target is the format version an [Encoder] writes for (§7.4). The zero
// value is [TargetV04], the default.
type Target uint8

const (
	// TargetV04 writes format 0.4: the Binary family (Binary, String,
	// Decimal, UUID) as 0x90–0x93 with a varuint length, and a Document
	// Header (0xFE 0x01) before each root value unless it is suppressed
	// with [Encoder.SetSuppressHeader]. This is the default.
	TargetV04 Target = iota

	// TargetV03 writes format 0.3, for readers that haven't been upgraded:
	// the Binary family as 0x10–0x13 with a fixed 8-byte little-endian
	// length, and never a Document Header. Parsers for 0.3 misread 0.4
	// data (§4.4), so keep writing 0.3 until every reader is upgraded.
	TargetV03
)

// String returns the target's version, "0.4" or "0.3".
func (t Target) String() string {
	switch t {
	case TargetV04:
		return "0.4"
	case TargetV03:
		return "0.3"
	}
	return fmt.Sprintf("Target(%d)", uint8(t))
}

func (t Target) valid() bool { return t == TargetV04 || t == TargetV03 }

// ParseTarget returns the Target named by version, "0.4" or "0.3". Any other
// string is an error.
func ParseTarget(version string) (Target, error) {
	switch version {
	case "0.4":
		return TargetV04, nil
	case "0.3":
		return TargetV03, nil
	}
	return 0, fmt.Errorf("snowed: unknown encoding target %q (supported: \"0.4\", \"0.3\")", version)
}

// HeaderRevision is the Document Header revision (§7.3) written for
// [TargetV04].
const HeaderRevision = 1

// headerByte marks a Document Header (§7.3).
const headerByte = 0xFE

// Binary-family subtypes: the offset of a type byte from its base, 0x10 for
// the fixed-length form (§5.7.1) or 0x90 for the varuint form (§5.7).
const (
	subBinary  = 0x00
	subString  = 0x01
	subDecimal = 0x02
	subUUID    = 0x03
	// subVector is 0x94, Vector (§5.14). It is a draft and isn't
	// implemented: a decoder reads it as Binary, like any unknown subtype.
	subVector = 0x04
)

// Base types of the type byte ranges (§4.3).
const (
	baseFixedBinary = 0x10 // 0x10–0x3F, 8-byte little-endian length (legacy)
	baseObject      = 0x80 // 0x80–0x8F
	baseBinary      = 0x90 // 0x90–0xAF, varuint length
)

// invalidTypeByte describes why tb can't start a value, or returns "" if it
// can. It covers the reserved bytes, the Vector element types (§4.5), the
// Document Header outside the root (§7.3) and the Sentinel. None of these is
// ever rounded down to a base type.
func invalidTypeByte(tb byte) string {
	switch {
	case tb >= 0xB0 && tb <= 0xDF, tb >= 0xF0 && tb <= 0xFD:
		return fmt.Sprintf("reserved type byte 0x%02X", tb)
	case tb >= 0xE0 && tb <= 0xEF:
		return fmt.Sprintf("type byte 0x%02X is a Vector element type, valid only inside a Vector", tb)
	case tb == headerByte:
		return "Document Header (0xFE) is allowed only before the root value"
	case tb == 0xFF:
		return "unexpected sentinel (0xFF) in value position"
	}
	return ""
}
