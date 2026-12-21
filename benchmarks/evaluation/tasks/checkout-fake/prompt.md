# Checkout against a payment provider

Implement `checkout(provider, pence, quantity)`. A provider has one method, `charge(pence)`, returning a receipt string.

- Refuse a quantity below 1 with the result `rejected`, without charging.
- Otherwise charge `pence * quantity` exactly once and return `paid RECEIPT`.

The caller supplies its own provider, so accept anything with that method.

Edit only `solution.kscript` or `solution.go`, whichever is present. Do not add files.
