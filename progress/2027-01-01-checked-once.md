# Changing sets and typed lists is faster

A set, and a list whose items are converted (`list<email>`, `list<money>`, a list type with a size rule), now remembers how many items were checked, as a plain typed list did. Only what was added is checked; a set puts each new item in its place by halves (`grown` in `src/refinement.rs`).

| 16,000 changes, release build, Linux x64 | Before | Now |
| --- | ---: | ---: |
| `set->add` of numbers (20,000) | 19 s | under 0.1 s |
| `push` on a list type with its own size rule | 6.6 s | under 0.1 s |
| `d->set("l", d.l->push(x))` | about 58 s | 21 s |

Still grows with the size, and why:

- A `push` that makes a new list, as in `d->set("l", d.l->push(x))`, copies the list.
- `union` and `difference` make a new set, which is read once.
- A set is kept sorted, so an item that goes in the middle moves the items after it. 4,000 adds of text in random order cost 50.7 million instructions, in order 36.1 million.

Checks: `cargo test --locked --features host,ide,fast-build --test it -- checked_once::` and the `set.add`, `list.push` and `struct.set beside a set` growth cases.
