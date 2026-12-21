package main

import "fmt"

func main() {
	for _, line := range run([]string{"add:Broken link", "add:Typo", "list", "close:9", "close:2", "delete:1", "add:Crash", "list", "delete:1"}) {
		fmt.Println(line)
	}
}
