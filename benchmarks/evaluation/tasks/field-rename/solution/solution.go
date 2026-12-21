package main

type Issue struct {
	ID       int
	Title    string
	Resolved bool
}

func open(issues []Issue) int {
	count := 0
	for _, issue := range issues {
		if !issue.Resolved {
			count++
		}
	}
	return count
}

func label(issue Issue) string {
	if issue.Resolved {
		return issue.Title + " (resolved)"
	}
	return issue.Title
}
