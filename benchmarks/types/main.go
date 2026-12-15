package main

import (
	"fmt"
	"strings"
)

type CompanyId int
type Username string

func companyId(id int) CompanyId {
	if id < 1 || id > 99999 {
		panic("invalid company")
	}
	return CompanyId(id)
}

func username(raw string) Username {
	name, ok := strings.CutPrefix(strings.TrimSpace(raw), "@")
	if !ok || len(name) < 3 || len(name) > 20 || strings.Contains(name, "..") ||
		strings.ContainsAny(name[:1], ".-") || strings.ContainsAny(name[len(name)-1:], ".-") {
		panic("invalid username")
	}
	for _, c := range name {
		if !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '_' || c == '.' || c == '-') {
			panic("invalid character")
		}
	}
	name = strings.ToLower(name)
	if name == "admin" || name == "root" {
		panic("reserved username")
	}
	return Username("@" + name)
}

func main() {
	inputs := []string{" @KiM ", "@JoAn_01", "@My.Team-7", "@ABCDEFGHIJKLMNOPQRST"}
	expected := []string{"kim", "joan_01", "my.team-7", "abcdefghijklmnopqrst"}
	total := 0
	for i := 0; i < 10000; i++ {
		index := i % 4
		rawId, raw := i+1, inputs[index]
		company := companyId(rawId)
		user := username(raw)
		for j := 0; j < 10; j++ {
			name := string(user)[1:]
			if name != expected[index] {
				panic("unexpected normalization")
			}
			total += int(company) + len(name) + j
		}
	}
	fmt.Println(total)
}
