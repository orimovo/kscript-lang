# The production command is 61,504 bytes smaller

Unreleased. [What each step gave, and the rules](../docs/performance.md#one-copy-of-the-same-code). The limit of 3,000,000 and its check did not change. No feature, check, limit, error or test is gone.

| Local musl build for x86-64 | Before | After | Change |
| --- | ---: | ---: | ---: |
| On `7805aa90`, where the work began, without the last commit | 2,867,688 | 2,807,176 | −60,512 |
| On `b557b645`, main at hand-in | 2,875,272 | 2,813,768 | −61,504 |

| Where the bytes are, on `7805aa90` | Before | After |
| --- | ---: | ---: |
| Machine code | 2,340,597 | 2,305,045 |
| Text and tables | 255,280 | 261,168 |
| Addresses to correct at startup | 142,536 | 124,968 |
| What they point to | 124,488 | 111,240 |

Since `0ebb4e21` main had grown by 302,432 bytes: regular expressions 32,107, errors in `///` text 21,339, typed forms and mappings 14,205, mistakes in a project 12,854, and six more kinds of sorts.

| Built program for Linux | Before | After |
| --- | ---: | ---: |
| `echo 1`, `loop`, `blocks`, `imported`, `interpolate`, `types`, native | 626,032 to 905,872 | The same, byte for byte in size |
| Two programs that call methods, native | 1,060,752 and 1,028,624 | 1,037,712 and 1,006,256 |
| Two more in the review, native: `trim`, and JSON with a sort | 985,200 and 1,099,760 | 963,024 and 1,078,608 |

## Checks

| Check | Result |
| --- | --- |
| Command of `7805aa90` against the one with the first four savings: 23,063 programs, 6,740 from the documents, examples and tests and the others damaged copies. `check`, `describe`, `explain`, `bytecode`, `test`, `--help` and `complete` at two places | Same status, output, errors and files. Only `emit-rust` differs, by the text of the runtime |
| The same against the one with all six savings, 23,105 programs with other damage. The 1,250 that `check` accepts also ran, and 36 of them were built natively and ran | Same. One endless loop differed on the busy machine and was the same when it ran alone: 10,000,000 lines, then the step limit |
| The last commit, which only passes the comparison in another way | Unit tests and the full run, not these two comparisons |
| Shared sort against the one of the standard library: 60,000 items rising, falling, mixed, with 7 and with 1 key | Same |
| Packed tables against the plain ones. A method by every type, name and count against a search of the plain table | Same |
| Links against the map of names that they replace, after each statement of a file | Same |
| Integration tests of the documents, completion, formatter, packages, projects, language, native programs and others: 731 with the features of CI, 273 without any | Passed |
| `cargo clippy --all-targets --all-features`, `tools/check.py` | Clean |
| Project files against `to_string_pretty`: control characters, limits of numbers, 100 levels, 100,000 letters | Same |

Best of seven on a busy Mac, in ms, production command before and after:

| Input | Rising | Falling | Mixed |
| --- | ---: | ---: | ---: |
| `check`, 20,000 functions | 277.0 / 279.9 | 283.5 / 283.0 | 285.8 / 281.6 |
| `check`, 9,000 structs | 289.9 / 290.7 | 296.3 / 305.7 | 348.8 / 347.1 |
| `describe`, 15,000 exports | 195.8 / 197.3 | 195.4 / 200.2 | 200.8 / 205.1 |
| `describe`, 6,000 exported structs | 182.6 / 182.0 | 185.7 / 183.1 | 235.3 / 235.0 |
| `check`, 3,000 comments with a link | 17.4 / 17.2 | 17.6 / 18.2 | 17.8 / 18.2 |
| 40 × `sortBy`, 9,999 texts | 64.8 / 66.8 | 75.3 / 76.4 | 161.2 / 159.7 |
| 40 × `common`, 9,999 texts | 42.7 / 49.2 | 29.3 / 23.0 | 43.4 / 44.5 |
| 200 × `keys`, 9,999 names | 47.5 / 40.9 | 43.9 / 45.5 | 47.4 / 50.0 |
| 60 × `entries` | 157.1 / 152.2 | 154.7 / 152.5 | 154.4 / 154.7 |
| 60 loops over names and values | 134.0 / 133.6 | 131.8 / 126.0 | 145.0 / 150.1 |
| 60 × `zip` | 60.6 / 62.9 | 56.7 / 55.5 | 56.3 / 56.3 |
| 100 loops over 9,999 letters | 96.2 / 99.9 | 99.0 / 105.3 | 113.6 / 109.4 |

400,000 calls of `trim`: 45.6 / 46.2. Start of `echo 1`: 6.0 / 5.9.

## Left

| What | Bytes | Why not now |
| --- | ---: | --- |
| Fields of a rule from `maps.rs` in the compiler | about −12,000 | Four waiting branches change `refinement.rs` |
| `made` for `chunk` and `window` | not measured | A waiting branch rewrites both lines |
| `kscript complete` | about −100,000 | It is a feature of the production command, and stays |

A merge with `feat/http-gaps` and `feat/accounts-2` meets one line in `compiler/scoped/inject.rs`, and `feat/http-gaps` one in `main.rs`: keep `maps::sort`.

## Review

By somebody else, at `b02a01bd` against `b557b645`. No code of the command changed in it.

| Check | Result |
| --- | --- |
| Own local musl builds | 2,875,520 to 2,814,016: 61,504 less, as above |
| Full run 51733124913, the Linux job | 2,813,936 bytes |
| Developer command: 25,311 programs, 16,874 of them damaged, 206,644 calls | Same status, output and errors |
| Production command: every fourth of them, 51,636 calls | Same |
| 67 libraries of kscript-libraries: `check`, `describe`, `test`, `lock` and others, with the files they leave | Same |
| 24 native programs on this Mac | Same output. None is larger |
| 74 odd projects and locks: names rising, falling, mixed and equal, 350,000 of them, cut, empty and deep text, 900 packages | Same output and files. Within 2% of the instructions, except `lib get`, which varies by up to 20% in both directions |
| 54 odd programs: the same orders, 20,000 calls or links, 9,000 mistakes | Same output. At most 21% more instructions, for files that hold only method calls |
| Merged with `feat/live-state`, `feat/script-files`, `feat/starters`, each alone | `cargo check` passes |

| Run on one machine, `package-growth` of 51733124913 | Before | After |
| --- | ---: | ---: |
| Start, starter and issues, ns | 924,940 and 951,958 | 745,420 and 726,164 |
| Requests: health, page, html, template, json, ns | 205,299, 439,837, 339,959, 1,013,297, 275,565 | 191,503, 368,016, 328,816, 852,419, 260,638 |

These say that nothing got slower, not that the change made it faster.

Fifteen parts were taken out one at a time. Seven failed a test at once. Four did not, and have one now:

| Taken out | New test |
| --- | --- |
| The table that refuses an unknown method on a value of `any` | `a_method_of_no_table_is_refused_by_type_name_and_count` |
| The limit of 10,000 items in the shared loop | `a_list_of_new_values_stops_at_the_limit` |
| The sort before equal folders of libraries are joined | `libraries_that_share_a_folder_load_it_once` |
| The order of the files in a folder, from the eleventh on. Migrations use it | `more_than_ten_files_of_a_folder_keep_the_order_of_their_names` |

Three have no test: the order of constants and of functions in the debugger, and of `handleX` hooks. A fourth, the sort of the private names of one type, cannot be seen: a type cannot name one twice.

Slow before and after this change, so not repaired here: 12,000 badly named functions in one file take 2.6 s to check, and 9,000 calls of unknown functions 2.1 s.
