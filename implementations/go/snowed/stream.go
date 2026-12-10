package snowed

import (
	"bytes"
	"encoding/binary"
	"errors"
	"io"
	"math"
)

// errStopFrame ends framing early at input the parser will reject: a type
// byte that can't start a value, a malformed varuint, or nesting past the
// depth limit. The parser then reports the error.
var errStopFrame = errors.New("stop framing")

// frameReader copies exactly one document's bytes (§7.1) from src: an
// optional Document Header and the root value, and nothing after it. It
// follows the same layout rules as the parser, but checks only what it needs
// to find the end of the value; the bytes are then decoded by the parser,
// which reports any error. Memory grows only as input actually arrives, so a
// huge length prefix can't force a large allocation.
type frameReader struct {
	src      io.Reader
	br       io.ByteReader // src, when it reads single bytes cheaply
	buf      bytes.Buffer
	one      [1]byte
	depth    int
	maxDepth int
}

// readDocumentFrame reads one document from src and returns its bytes. It
// returns io.EOF if src is at its end before the first byte.
func readDocumentFrame(src io.Reader, maxDepth int) ([]byte, error) {
	f := &frameReader{src: src, maxDepth: maxDepth}
	f.br, _ = src.(io.ByteReader)
	tb, err := f.readByte()
	if err != nil {
		return nil, err // io.EOF: no document at all
	}
	if tb == headerByte {
		if _, err := f.varuint(); err != nil {
			return f.result(err)
		}
		if tb, err = f.readByte(); err != nil {
			return f.result(err)
		}
	}
	return f.result(f.value(tb))
}

// result returns the framed bytes, leaving malformed or truncated input for
// the parser to report. Other read errors are returned as they are.
func (f *frameReader) result(err error) ([]byte, error) {
	if err != nil && err != errStopFrame && err != io.EOF && err != io.ErrUnexpectedEOF {
		return nil, err
	}
	return f.buf.Bytes(), nil
}

func (f *frameReader) readByte() (byte, error) {
	var b byte
	if f.br != nil {
		c, err := f.br.ReadByte()
		if err != nil {
			return 0, err
		}
		b = c
	} else {
		if _, err := io.ReadFull(f.src, f.one[:]); err != nil {
			return 0, err
		}
		b = f.one[0]
	}
	f.buf.WriteByte(b)
	return b, nil
}

// copyN copies n bytes from src.
func (f *frameReader) copyN(n uint64) error {
	if n > math.MaxInt64 {
		n = math.MaxInt64 // more than any input holds; ends at EOF
	}
	_, err := io.CopyN(&f.buf, f.src, int64(n))
	return err
}

// varuint reads a varuint (§3.3), stopping after 10 bytes.
func (f *frameReader) varuint() (uint64, error) {
	start := f.buf.Len()
	for i := 0; i < binary.MaxVarintLen64; i++ {
		c, err := f.readByte()
		if err != nil {
			return 0, err
		}
		if c&0x80 == 0 {
			v, _, err := parseVaruint(f.buf.Bytes()[start:])
			if err != nil {
				return 0, errStopFrame
			}
			return v, nil
		}
	}
	return 0, errStopFrame
}

func (f *frameReader) enter() error {
	if f.depth >= f.maxDepth {
		return errStopFrame
	}
	f.depth++
	return nil
}

// value reads the rest of a value whose type byte tb has been read, using
// the layouts of §4.3.
func (f *frameReader) value(tb byte) error {
	switch {
	case tb <= 0x03:
		return nil
	case tb <= 0x0F:
		return f.copyN(8)
	case tb <= 0x3F:
		if err := f.copyN(8); err != nil {
			return err
		}
		b := f.buf.Bytes()
		return f.copyN(binary.LittleEndian.Uint64(b[len(b)-8:]))
	case tb <= 0x7F:
		if err := f.enter(); err != nil {
			return err
		}
		defer func() { f.depth-- }()
		for {
			next, err := f.readByte()
			if err != nil {
				return err
			}
			if next == 0xFF {
				return nil
			}
			if err := f.value(next); err != nil {
				return err
			}
		}
	case tb <= 0x8F:
		if err := f.enter(); err != nil {
			return err
		}
		defer func() { f.depth-- }()
		for {
			keyLen, err := f.readByte()
			if err != nil {
				return err
			}
			if keyLen == 0x00 {
				return nil
			}
			if err := f.copyN(uint64(keyLen)); err != nil {
				return err
			}
			vt, err := f.readByte()
			if err != nil {
				return err
			}
			if vt == 0xFF {
				return nil
			}
			if err := f.value(vt); err != nil {
				return err
			}
		}
	case tb <= 0xAF:
		n, err := f.varuint()
		if err != nil {
			return err
		}
		return f.copyN(n)
	}
	// Reserved, Vector element type, Document Header or Sentinel.
	return errStopFrame
}
