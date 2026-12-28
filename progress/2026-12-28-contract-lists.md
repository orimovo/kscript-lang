# A list of a contract

`list<Store>` holds different structs that meet `Store` (parity 01-127). Each item is wrapped where it enters, as a single value already is, so the runtime is unchanged. Items enter by a written list, `->push`, `->prepend` or a write by index; no other list turns into one.

A missing method was already reported where the value is handed over, so that part needed no change.

Checks: `cargo test --test it records:: generics::`.
Gaps: `->first()`, `->last()`, `->insert`, `->replaceAt`, and a contract inside `map<…>`.

Size, Linux x64, this and `check.ban` together: the production command grows from 3,071,872 to 3,078,360 bytes (+6,488). The runtime of built programs did not change.
