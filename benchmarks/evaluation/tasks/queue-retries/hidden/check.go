package main

import "fmt"

func main() {
	for _, line := range drain([]string{"a:2", "b:0", "c:5"}, 3) {
		fmt.Println(line)
	}
}
