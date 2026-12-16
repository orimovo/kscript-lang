// A fixed number of clients, one fresh loopback connection per request.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"
)

type probe struct {
	Request, Body string
	Status        int
	Headers       map[string]string
}

func (p probe) check(raw []byte) error {
	head, body, ok := bytes.Cut(raw, []byte("\r\n\r\n"))
	if !ok || len(raw) > 8192 || string(body) != p.Body {
		return fmt.Errorf("unexpected body %q", body)
	}
	lines := strings.Split(string(head), "\r\n")
	if !strings.HasPrefix(lines[0], fmt.Sprintf("HTTP/1.1 %d ", p.Status)) {
		return fmt.Errorf("unexpected status %q", lines[0])
	}
	headers := make(map[string]string)
	for _, line := range lines[1:] {
		key, value, ok := strings.Cut(line, ":")
		key = strings.ToLower(key)
		_, duplicate := headers[key]
		if !ok || duplicate || key == "transfer-encoding" || key == "set-cookie" {
			return fmt.Errorf("unexpected header %q", line)
		}
		headers[key] = strings.TrimSpace(value)
	}
	if headers["content-length"] != strconv.Itoa(len(body)) {
		return fmt.Errorf("incorrect content length")
	}
	for k, expected := range p.Headers {
		if headers[k] != expected {
			return fmt.Errorf("got %s: %q, expected %q", k, headers[k], expected)
		}
	}
	return nil
}

func (p probe) request(addr string) (int64, error) {
	start := time.Now()
	deadline := start.Add(3 * time.Second)
	dialer := net.Dialer{Deadline: deadline, KeepAlive: -1}
	c, err := dialer.Dial("tcp4", addr)
	if err != nil {
		return 0, err
	}
	defer c.Close()
	if err = c.SetDeadline(deadline); err != nil {
		return 0, err
	}
	if _, err = io.WriteString(c, p.Request); err != nil {
		return 0, err
	}
	raw, err := io.ReadAll(io.LimitReader(c, 8193))
	if err != nil {
		return 0, err
	}
	ns := time.Since(start).Nanoseconds()
	return ns, p.check(raw)
}

func main() {
	var probes []probe
	if len(os.Args) != 4 || json.NewDecoder(os.Stdin).Decode(&probes) != nil || len(probes) == 0 {
		panic("usage: client PORT CLIENTS REQUESTS < probes.json")
	}
	port, _ := strconv.Atoi(os.Args[1])
	clients, _ := strconv.Atoi(os.Args[2])
	total, _ := strconv.Atoi(os.Args[3])
	if port < 1 || port > 65535 || (clients != 1 && clients != 8) || total < 1 || total > 4096 || total%clients != 0 || total%len(probes) != 0 {
		panic("invalid arguments")
	}
	addr := "127.0.0.1:" + strconv.Itoa(port)
	ns := make([]int64, total)
	gate := make(chan struct{})
	var ready, done sync.WaitGroup
	ready.Add(clients)
	done.Add(clients)
	for id := 0; id < clients; id++ {
		go func(id int) {
			defer done.Done()
			ready.Done()
			<-gate
			for i := id * total / clients; i < (id+1)*total/clients; i++ {
				var err error
				ns[i], err = probes[i%len(probes)].request(addr)
				if err != nil {
					panic(fmt.Sprintf("probe %d failed: %v", i%len(probes), err))
				}
			}
		}(id)
	}
	ready.Wait()
	start := time.Now()
	close(gate)
	done.Wait()
	wall := time.Since(start).Nanoseconds()
	if err := json.NewEncoder(os.Stdout).Encode(map[string]any{"latencyNs": ns, "wallNs": wall}); err != nil {
		panic(err)
	}
}
