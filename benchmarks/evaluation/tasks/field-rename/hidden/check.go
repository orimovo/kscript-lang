package main

import "fmt"

func main() {
	done := Issue{ID: 1, Title: "closed door", Resolved: true}
	todo := Issue{ID: 2, Title: "Still closed", Resolved: false}
	fmt.Println(open([]Issue{done, todo}))
	fmt.Println(label(done))
	fmt.Println(label(todo))
}
