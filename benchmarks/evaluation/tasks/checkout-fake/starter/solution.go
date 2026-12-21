package main

type Provider interface{ charge(pence int) string }

func checkout(provider Provider, pence, quantity int) string {
	return ""
}
