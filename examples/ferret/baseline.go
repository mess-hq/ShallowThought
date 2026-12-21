package main

// Copyright 2018-2026 MontFerret. Apache-2.0 (see LICENSE).
// Extracted from pkg/runtime/string_utils.go. Package and imports changed.
import "strings"

const jsonHex = "0123456789abcdef"

func writeString(buf *strings.Builder, s string) {
	buf.WriteByte('"')

	for _, r := range s {
		switch r {
		case '\\', '"':
			buf.WriteByte('\\')
			buf.WriteRune(r)
		case '\b':
			buf.WriteString(`\b`)
		case '\f':
			buf.WriteString(`\f`)
		case '\n':
			buf.WriteString(`\n`)
		case '\r':
			buf.WriteString(`\r`)
		case '\t':
			buf.WriteString(`\t`)
		default:
			if r < 0x20 {
				buf.WriteString(`\u00`)
				buf.WriteByte(jsonHex[r>>4])
				buf.WriteByte(jsonHex[r&0x0f])

				continue
			}

			buf.WriteRune(r)
		}
	}

	buf.WriteByte('"')
}
