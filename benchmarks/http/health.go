package main

import (
	"net/http"
	"os"
)

func health(w http.ResponseWriter, r *http.Request) {
	if r.Method != "GET" || r.URL.Path != "/health" {
		http.NotFound(w, r)
		return
	}
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Security-Policy", "default-src 'none'")
	w.Write([]byte("ok"))
}

func main() {
	panic(http.ListenAndServe(os.Args[1], http.HandlerFunc(health)))
}
