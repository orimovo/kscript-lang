package main

import (
	"strings"
	"testing"
)

func TestResponseContract(t *testing.T) {
	const good = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-Frame-Options: DENY\r\n\r\n雪"
	p := probe{Status: 200, Body: "雪", Headers: map[string]string{"x-frame-options": "DENY"}}
	if err := p.check([]byte(good)); err != nil {
		t.Fatal(err)
	}
	for _, change := range [][2]string{
		{"200", "404"},
		{"雪", "猫"},
		{"3", "1"},
		{"DENY", "SAMEORIGIN"},
		{"DENY", "DENY\r\nx-frame-options: DENY"},
		{"DENY", "DENY\r\nSet-Cookie: fixture"},
		{"DENY", "DENY\r\nTransfer-Encoding: chunked"},
		{"DENY", "DENY\r\nOther: " + strings.Repeat("x", 8192)},
	} {
		if p.check([]byte(strings.Replace(good, change[0], change[1], 1))) == nil {
			t.Errorf("accepted replacement of %q", change[0])
		}
	}
}
