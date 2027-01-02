# A method and a `var` write a field of a struct (L-1)

`this.count += 1`, `this.total = x`, `this.parent[x] = y` and the same on a `var` of a struct or record. The compiler copies the value, writes into the copy with `SetPath`, checks the copy as a new value of the struct and only then stores it. See [writing a field](../docs/language.md#writing-a-field). Cases: `tests/field_writes.rs`.

A write costs a copy of the containers on its way and a check of the whole struct. Measured on Linux x64, release build: 200,000 writes `this.count += 1` to a struct of one field take 0.11 s, about 0.5 µs each; the same count in a local takes under 0.01 s. A struct with large lists pays for them on each write; that is not measured.

After review: a write in a loop or a `try` drops what was proved of the fields; a struct writes its own private fields (the new `Reproof` instruction gives back the mark a write takes off, only for the very type whose names were checked); a path does not go through `any`; a field assignment on a model's row is allowed and documented.

Open: `->set` on a row checks neither the field's name nor its type, on main and here, so the assignment is the stricter of the two until the one write path. A method whose loop writes `this` under a null test refuses a nullable use with `KS_IMMUTABLE` instead of `KS_NULLABLE`, which a whole assignment does on main too.

Not done here: `->set` and `->merge` keep their own path; the one path for every write is the next change.
