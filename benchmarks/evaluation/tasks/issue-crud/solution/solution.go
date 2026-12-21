package main

import (
	"fmt"
	"strings"
)

func run(commands []string) []string {
	type issue struct {
		id     int
		title  string
		closed bool
	}
	var issues []issue
	var out []string
	next := 1
	for _, command := range commands {
		verb, rest, _ := strings.Cut(command, ":")
		switch verb {
		case "list":
			for _, i := range issues {
				state := "open"
				if i.closed {
					state = "closed"
				}
				out = append(out, fmt.Sprintf("#%d %s %s", i.id, state, i.title))
			}
		case "add":
			issues = append(issues, issue{id: next, title: rest})
			next++
		default:
			var kept []issue
			found := false
			for _, i := range issues {
				if fmt.Sprint(i.id) != rest {
					kept = append(kept, i)
					continue
				}
				found = true
				if verb == "close" {
					i.closed = true
					kept = append(kept, i)
				}
			}
			issues = kept
			if !found {
				out = append(out, "missing "+rest)
			}
		}
	}
	return out
}
