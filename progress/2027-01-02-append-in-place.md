# Appending to a text in place

`s += x` and `s = s + x` on a `var` of type `string` no longer copy the whole text each time. The two ops that ended such a line, `Binary("+")` and `Store`, are now one, `Append`. It is given the text that was read before the right side ran, and grows the local only where the local still holds that very buffer; otherwise it does what `+` did. A second holder makes the next append copy, so no holder sees a change. Steps are charged as before, and the memory limit still holds.

Linux x64, release build, VM, best of five, appends of 100 bytes:

| Text built | Before | After |
| --- | --- | --- |
| 10 KB | 3 ms | 3 ms |
| 100 KB | 10 ms | 3 ms |
| 1 MB | 999 ms | 4 ms |

A built program: 875 ms before and 5 ms after at 1 MB. A loop of appends of 100 bytes under `--memory 64MB` succeeds and fails at the same of the lengths tried (10 MB runs, 14 MB stops with KS_MEMORY).

Not changed: `s = s + a + b` (only the last `+` of a line is looked at, and it does not hold `s`), a field or an item (`this.text += x`), and a `var` of type `string?` or `any`.

Checks: `cargo test --features ide,testing,host --test it append::`.
