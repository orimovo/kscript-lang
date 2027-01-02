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

## Views

`<k:for>` builds its markup with `#out +=`, so a view grows its text in place too, in every form: a test per form is in `tests/view_html.rs`, and the markup is byte for byte what it was. A loop of one `<li>` per row, Linux x64, release build, best of five, with the process start in the time:

| Rows | VM before → after | Built before → after | Steps on main | Steps with step weights (#1054) |
| --- | ---: | ---: | ---: | ---: |
| 100 | 2.6 → 2.8 ms | 2.4 → 2.3 ms | 3,929 → 3,827 | 4,052 → 3,832 |
| 1,000 | 5.1 → 4.5 ms | 4.9 → 3.6 ms | 39,029 → 38,027 | 66,527 → 38,123 |
| 10,000 | 263 → 17 ms | 163 → 18 ms | 390,029 → 380,027 | 3,286,781 → 380,813 |

`kscript/markdown`, `testAPageThatExtrasChangeWithoutAddingStaysInAReply`, the fewest steps it passes under: 36.5 million on main and with this change; 42.0 million with #1054, 37.5 million with both. With the charge for copied text switched off it is 37.5 million still, so no text copy is left in that count. What remains is the parsing itself, which this change does not reach.

## The charge, once steps count copied text

Whoever merges second, this or #1054, charges an append in place for the bytes added, and for the whole text where its room grew or another holder made it copy (ruled 2 January 2027). An append that cannot be done in place is charged in full by `+`. The charge comes before the append, so that a run without steps left does not start the copy and a refused append changes nothing: in `src/values.rs`, `grow` decides first whether the whole text will be copied (another holder has the buffer, or its room is too small for what is added), calls `room::copied` for that length or for the added bytes in place of `room::work`, and only then appends. The figures above with #1054 are of a build that charged the same amounts after the copy.

A shared text is no longer copied by `Rc::make_mut`: it takes the same path as a first append, which asks the memory budget for the length before the copy (Maren's LOW). The two paths end in the same limit error, so no test can tell them apart; the holder tests cover the copy.

The growth case `string.append` is linear on both backends and has left `benchmarks/growth/known.json`: `python3 -B tools/growth.py --kscript target/release/kscript --only '^string\.append' --backends fast,native` gives order 1.00 for both. `string.append text` (interpolation) stays listed.
