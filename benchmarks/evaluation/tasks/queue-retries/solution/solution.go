package main

import (
	"strconv"
	"strings"
)

func drain(jobs []string, limit int) []string {
	type job struct {
		name            string
		failures, tries int
	}
	var queue []job
	for _, text := range jobs {
		name, n, _ := strings.Cut(text, ":")
		failures, _ := strconv.Atoi(n)
		queue = append(queue, job{name: name, failures: failures})
	}
	var out []string
	for at := 0; at < len(queue); at++ {
		j := queue[at]
		j.tries++
		switch {
		case j.tries > j.failures:
			out = append(out, "ok "+j.name)
		case j.tries >= limit:
			out = append(out, "dead "+j.name)
		default:
			out = append(out, "retry "+j.name)
			queue = append(queue, j)
		}
	}
	return out
}
