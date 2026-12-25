// atk ADDR split N GAPus LOADCLIENTS PATH     latency of a request whose head comes in two pieces beside a load
// atk ADDR load SECONDS CLIENTS PATH          requests a second, codes and latency
// atk ADDR burst N PATH                       N connections at once, codes
package main

import (
	"bytes"
	"fmt"
	"io"
	"math/rand"
	"net"
	"os"
	"sort"
	"strconv"
	"sync"
	"sync/atomic"
	"time"
)

var addr string

func whole(b []byte) string {
	i := bytes.Index(b, []byte("\r\n\r\n"))
	if i < 0 {
		return "CUT"
	}
	j := bytes.Index(bytes.ToLower(b[:i+2]), []byte("content-length: "))
	if j < 0 {
		return "NOLEN"
	}
	k := bytes.IndexByte(b[j:], '\r')
	n, _ := strconv.Atoi(string(b[j+16 : j+k]))
	if n != len(b)-i-4 {
		return "CUT"
	}
	return string(b[9:12])
}
func ask(path string, gap time.Duration) (string, time.Duration) {
	t := time.Now()
	c, err := net.DialTimeout("tcp", addr, 20*time.Second)
	if err != nil {
		return "dial", time.Since(t)
	}
	defer c.Close()
	c.SetDeadline(time.Now().Add(30 * time.Second))
	head := []byte("GET " + path + " HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")
	if gap > 0 {
		c.Write(head[:20])
		time.Sleep(gap)
		t = time.Now()
		head = head[20:]
	}
	if _, err = c.Write(head); err != nil {
		return "write", time.Since(t)
	}
	b, err := io.ReadAll(c)
	if err != nil {
		return "reset", time.Since(t)
	}
	return whole(b), time.Since(t)
}
func show(v []time.Duration) string {
	sort.Slice(v, func(i, j int) bool { return v[i] < v[j] })
	if len(v) == 0 {
		return "none"
	}
	q := func(s float64) float64 {
		return float64(v[min(len(v)-1, int(float64(len(v))*s))].Microseconds()) / 1000
	}
	return fmt.Sprintf("p50 %7.2f p95 %7.2f p99 %7.2f max %7.2f ms", q(.5), q(.95), q(.99), q(1))
}
func num(i int) int { n, _ := strconv.Atoi(os.Args[i]); return n }

type sum struct {
	sync.Mutex
	codes map[string]int
	v     []time.Duration
}

func (s *sum) add(c string, d time.Duration) {
	s.Lock()
	s.codes[c]++
	s.v = append(s.v, d)
	s.Unlock()
}
func load(clients int, path string, stop *atomic.Bool) (*sum, *sync.WaitGroup) {
	s, w := &sum{codes: map[string]int{}}, &sync.WaitGroup{}
	for i := 0; i < clients; i++ {
		w.Add(1)
		go func() {
			defer w.Done()
			for !stop.Load() {
				s.add(ask(path, 0))
			}
		}()
	}
	return s, w
}
func main() {
	addr = os.Args[1]
	var stop atomic.Bool
	switch os.Args[2] {
	case "split":
		s, w := load(num(5), os.Args[6], &stop)
		time.Sleep(100 * time.Millisecond)
		p := &sum{codes: map[string]int{}}
		for i := 0; i < num(3); i++ {
			p.add(ask("/health", time.Duration(num(4))*time.Microsecond))
		}
		stop.Store(true)
		w.Wait()
		fmt.Println(show(p.v), p.codes, "load", s.codes)
	case "load":
		t := time.Now()
		s, w := load(num(4), os.Args[5], &stop)
		time.Sleep(time.Duration(num(3)) * time.Second)
		stop.Store(true)
		took := time.Since(t)
		w.Wait()
		fmt.Printf("%.0f/s %s %v\n", float64(len(s.v))/took.Seconds(), show(s.v), s.codes)
	case "flood", "refused": // SECONDS FLOODERS CLIENTS PATH
		var n atomic.Int64
		for i := 0; i < num(4); i++ {
			go func() {
				for !stop.Load() {
					if c, err := net.Dial("tcp", addr); err == nil {
						if os.Args[2] == "refused" {
							io.Copy(io.Discard, c)
						}
						c.(*net.TCPConn).SetLinger(0)
						c.Close()
						n.Add(1)
					}
				}
			}()
		}
		s, w := load(num(5), os.Args[6], &stop)
		time.Sleep(time.Duration(num(3)) * time.Second)
		stop.Store(true)
		w.Wait()
		fmt.Printf("%d/s come and leave; %.0f/s %s %v\n", n.Load()/int64(num(3)), float64(len(s.v))/float64(num(3)), show(s.v), s.codes)
	case "held": // SECONDS HELD CLIENTS PATH
		var held []net.Conn
		for i := 0; i < num(4); i++ {
			c, err := net.Dial("tcp", addr)
			if err != nil {
				panic(err)
			}
			if i%2 == 0 {
				c.Write([]byte("GET /he"))
			}
			held = append(held, c)
		}
		s, w := load(num(5), os.Args[6], &stop)
		time.Sleep(time.Duration(num(3)) * time.Second)
		stop.Store(true)
		w.Wait()
		fmt.Printf("%.0f/s %s %v\n", float64(len(s.v))/float64(num(3)), show(s.v), s.codes)
		for _, c := range held {
			c.Close()
		}
	case "sparse": // SECONDS CLIENTS MAXGAPus: requests now and then, whole and in pieces
		s, w := &sum{codes: map[string]int{}}, &sync.WaitGroup{}
		for i := 0; i < num(4); i++ {
			w.Add(1)
			r := rand.New(rand.NewSource(int64(i)))
			go func() {
				defer w.Done()
				for !stop.Load() {
					time.Sleep(time.Duration(r.Intn(3000)) * time.Microsecond)
					s.add(ask("/health", time.Duration(r.Intn(2)*r.Intn(num(5)))*time.Microsecond))
				}
			}()
		}
		time.Sleep(time.Duration(num(3)) * time.Second)
		stop.Store(true)
		w.Wait()
		over := map[int]int{}
		for _, d := range s.v {
			for _, ms := range []int{2, 4, 20, 40, 1000} {
				if d > time.Duration(ms)*time.Millisecond {
					over[ms]++
				}
			}
		}
		fmt.Println(show(s.v), s.codes, "over ms:", over)
	case "burst":
		s, w := &sum{codes: map[string]int{}}, &sync.WaitGroup{}
		for i := 0; i < num(3); i++ {
			w.Add(1)
			go func() { defer w.Done(); s.add(ask(os.Args[4], 0)) }()
		}
		w.Wait()
		fmt.Println(show(s.v), s.codes)
	}
}
