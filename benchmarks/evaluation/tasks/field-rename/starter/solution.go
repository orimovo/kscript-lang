package main

type Issue struct {
	ID     int
	Title  string
	Closed bool
}

func open(issues []Issue) int {
	count := 0
	for _, issue := range issues {
		if !issue.Closed {
			count++
		}
	}
	return count
}

func label(issue Issue) string {
	if issue.Closed {
		return issue.Title + " (closed)"
	}
	return issue.Title
}
