package main

import "fmt"

type fake struct{}

func (fake) charge(pence int) string {
	fmt.Println("charge", pence)
	return fmt.Sprintf("r-%d", pence)
}

func main() {
	fmt.Println(checkout(fake{}, 1250, 2))
	fmt.Println(checkout(fake{}, 1250, 0))
	fmt.Println(checkout(fake{}, 7, 1))
}
