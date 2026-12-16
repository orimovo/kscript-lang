package main

import (
	"fmt"
	"html"
	"net/http"
	"os"
	"strconv"
	"strings"
)

type issue struct {
	id     int
	title  string
	points int
	open   bool
}

func escape(text string) string {
	return strings.ReplaceAll(html.EscapeString(text), "&#34;", "&quot;")
}

func report(r *http.Request) (int, string, string) {
	const text = "text/plain; charset=utf-8"
	if r.Method != "GET" {
		return 405, text, "Use GET"
	}
	if r.URL.Path == "/health" {
		return 200, text, "ok"
	}
	if r.URL.Path != "/issues" && r.URL.Path != "/api/issues" {
		return 404, text, "Missing"
	}
	if r.URL.RawQuery != "state=open" && r.URL.RawQuery != "state=closed" {
		return 422, text, "Invalid state"
	}
	issues := []issue{
		{1, "Filter <tags> & links", 3, true},
		{2, "Fix 'export'", 5, false},
		{3, "Read \"notes\"", 1, true},
		{4, "Résumé → PDF", 8, false},
		{5, "Sort 雪", 2, true},
		{6, "Save A & B", 2, false},
	}
	open := r.URL.RawQuery == "state=open"
	api := r.URL.Path == "/api/issues"
	count, points := 0, 0
	var rows strings.Builder
	for _, item := range issues {
		if item.open == open {
			count++
			points += item.points
			if !api {
				fmt.Fprintf(&rows, "<li>#%d %s (%d)</li>", item.id, escape(item.title), item.points)
			}
		}
	}
	if api {
		return 200, "application/json", fmt.Sprintf(`{"count":%d,"points":%d}`, count, points)
	}
	viewer := r.Header.Get("X-Viewer")
	if r.Header.Values("X-Viewer") == nil {
		viewer = "Guest"
	}
	return 200, "text/html; charset=utf-8", fmt.Sprintf(
		"<!doctype html><h1>%s · %d issues · %d points</h1><ol>%s</ol>", escape(viewer), count, points, rows.String())
}

func serve(w http.ResponseWriter, r *http.Request) {
	status, mime, body := report(r)
	h := w.Header()
	h.Set("Content-Type", mime)
	h.Set("Content-Length", strconv.Itoa(len(body)))
	h.Set("Cache-Control", "no-store")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("Cross-Origin-Resource-Policy", "same-origin")
	h.Set("Cross-Origin-Opener-Policy", "same-origin")
	h.Set("Permissions-Policy", "camera=(), microphone=(), geolocation=()")
	h.Set("X-Frame-Options", "DENY")
	csp := "default-src 'none'"
	if strings.HasPrefix(mime, "text/html") {
		csp += "; frame-ancestors 'none'; form-action 'self'; base-uri 'none'"
	}
	h.Set("Content-Security-Policy", csp)
	if status == 405 {
		h.Set("Allow", "GET")
	}
	w.WriteHeader(status)
	w.Write([]byte(body))
}

func main() {
	panic(http.ListenAndServe("127.0.0.1:"+os.Args[1], http.HandlerFunc(serve)))
}
