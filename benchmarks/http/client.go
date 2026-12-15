package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"os"
	"strconv"
	"sync"
	"time"
)

var req = []byte("GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
var fields = []string{"connection: close", "content-length: 2", "x-content-type-options: nosniff", "content-security-policy: default-src 'none'", "content-type: text/plain; charset=utf-8"}

func sample(addr string) (int64, error) {
	start := time.Now()
	until := start.Add(3 * time.Second)
	dialer := net.Dialer{Deadline: until, KeepAlive: -1}
	c, err := dialer.Dial("tcp4", addr)
	if err != nil {
		return 0, err
	}
	defer c.Close()
	if err = c.SetDeadline(until); err != nil {
		return 0, err
	}
	if _, err = c.Write(req); err != nil {
		return 0, err
	}
	raw, err := io.ReadAll(io.LimitReader(c, 8193))
	if err != nil {
		return 0, err
	}
	if err = c.Close(); err != nil {
		return 0, err
	}
	ns := time.Since(start).Nanoseconds()
	head, body, ok := bytes.Cut(raw, []byte("\r\n\r\n"))
	if !ok || len(raw) > 8192 || string(body) != "ok" {
		return 0, fmt.Errorf("invalid response")
	}
	lines := bytes.Split(bytes.ToLower(head), []byte("\r\n"))
	if string(lines[0]) != "http/1.1 200 ok" {
		return 0, fmt.Errorf("invalid status")
	}
	for _, field := range fields {
		found := false
		for _, line := range lines[1:] {
			if string(line) == field {
				found = true
				break
			}
		}
		if !found {
			return 0, fmt.Errorf("missing %s", field)
		}
	}
	return ns, nil
}
func main() {
	if len(os.Args) != 4 {
		panic("usage: client 127.0.0.1:port clients total")
	}
	addr := os.Args[1]
	host, _, err := net.SplitHostPort(addr)
	clients, _ := strconv.Atoi(os.Args[2])
	total, _ := strconv.Atoi(os.Args[3])
	if err != nil || host != "127.0.0.1" || (clients != 1 && clients != 8) || total%clients != 0 || total < 8 || total > 4096 {
		panic("bad parameters")
	}
	gate := make(chan struct{})
	var ready, done sync.WaitGroup
	ready.Add(clients)
	done.Add(clients)
	latencies := make([]int64, total)
	errors := make([]error, total)
	for k := 0; k < clients; k++ {
		go func(id int) {
			defer done.Done()
			ready.Done()
			<-gate
			for i := id * (total / clients); i < (id+1)*(total/clients); i++ {
				latencies[i], errors[i] = sample(addr)
			}
		}(k)
	}
	ready.Wait()
	start := time.Now()
	close(gate)
	done.Wait()
	wall := time.Since(start).Nanoseconds()
	verified := make([]int64, 0, total)
	failures := []string{}
	for i, v := range latencies {
		if errors[i] != nil {
			failures = append(failures, errors[i].Error())
		} else {
			verified = append(verified, v)
		}
	}
	json.NewEncoder(os.Stdout).Encode(map[string]any{"wallNs": wall, "latencyNs": verified, "errors": failures})
}
