package main

type Provider interface{ charge(pence int) string }

func checkout(provider Provider, pence, quantity int) string {
	if quantity < 1 {
		return "rejected"
	}
	return "paid " + provider.charge(pence*quantity)
}
