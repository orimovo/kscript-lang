# A method and a `var` write a field of a struct (L-1)

`this.count += 1`, `this.total = x`, `this.parent[x] = y` and the same on a `var` of a struct or record. The compiler copies the value, writes into the copy with `SetPath`, checks the copy as a new value of the struct and only then stores it. See [writing a field](../docs/language.md#writing-a-field). Cases: `tests/field_writes.rs`.

A write costs a copy of the containers on its way and a check of the whole struct. Measured on Linux x64, release build: 200,000 writes `this.count += 1` to a struct of one field take 0.11 s, about 0.5 µs each; the same count in a local takes under 0.01 s. A struct with large lists pays for them on each write; that is not measured.

Not done here: `->set` and `->merge` keep their own path; the one path for every write is the next change.
