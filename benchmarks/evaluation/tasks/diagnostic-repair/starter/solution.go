package main

import "fmt"

type Issue struct {
	ID     int
	Title  string
	Closed bool
}

func summary(id int, title string) string {
	issue := Issue{ID: id, Title: title, Clsoed: false}
	state := "open"
	if issue.Closed {
		state = "closed"
	}
	return fmt.Sprintf("#%d %s (%s)", issue.Number, issue.Title, state)
}
