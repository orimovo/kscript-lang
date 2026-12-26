# `kscript check` stays in proportion to its file

`package-growth` failed on six `check.*` cases after the unused code warnings ([lang#455](https://github.com/orimovo/kscript-lang/pull/455)).

| Cost | Cause | Now |
| --- | --- | --- |
| Per declaration, the whole set of names | `extend` of a sorted set in `shown` | A hash set |
| Per name, parameter or `else`, the whole file | Linear searches of words and tokens | Binary search |
| Per diagnostic, the whole file | `codes::enrich` read the file and counted its lines again | `enrich_all` keeps both for the list |
| Per warning, the whole file and every `allow` | `lint::allowed` | Line starts, and the allows of that line only |

`check.constants` left [known.json](../benchmarks/growth/known.json). `check.allowed` is a new case for the `allow` comments.

## Found in review

| Fault or change | Now |
| --- | --- |
| The search for the function of a binding took the functions as sorted. The function that makes a found block again stands last with the block's span, so `KS_UNUSED` of a later function's local was lost | The file is cut into pieces that do not overlap, each with the first function of the list that holds it, as before the change. `lint::a_function_after_a_found_block_keeps_its_own_scope` |
| Keeping only the outermost ranges, the first repair, lost it in a `look`: each look is listed before the function that makes the whole component | The same pieces. `component_looks::a_name_that_one_look_reads_is_still_unused_in_another` |
| Words of `///` comments are in file order, so `KS_ELSE_RETURN` is at the real `else` when a comment before it says `else` | Kept. `lint::an_else_that_a_doc_comment_mentions_is_not_the_one_warned_about` |
| A diagnostic with `"file": ""` was taken as already read | `Option<String>` |

## Measured

Instructions of `kscript check`, macOS arm64, millions at n = 500, 1000, 2000 and the order of growth.

| Case | Before | Order | After | Order |
| --- | --- | ---: | --- | ---: |
| bindings | 386, 870, 2369 | 1.63 | 103, 151, 263 | 1.24 |
| functions | 437, 946, 2328 | 1.44 | 160, 284, 540 | 1.05 |
| call chain | 146, 289, 707 | 1.54 | 126, 220, 430 | 1.16 |
| structs | 265, 592, 1619 | 1.65 | 210, 395, 783 | 1.07 |
| list literal | 40, 44, 62 | 2.04 | 39, 43, 53 | 1.05 |
| map literal | 46, 61, 109 | 1.71 | 45, 56, 78 | 0.96 |
| constants | 671, 1536, 4086 | 1.56 | 138, 237, 436 | 1.01 |
| all lines allowed | 289, 996, 3795 | 1.98 | 66, 100, 167 | 1.01 |

## Checked

| What | Result |
| --- | --- |
| `check` of 2,332 KScript files of both repositories and a few made to stress the change, old against new | same output and exit codes |
| `lint::`, `lsp::`, `mistakes::`, `diagnostics::`, `worker::`, `docs_drift` | 153 passed |
| `tools/growth.py --only '^check\.'` | passes |

Not run here: Linux instruction counts (CI), Windows, the library tests.
