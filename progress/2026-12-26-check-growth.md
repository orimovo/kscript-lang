# `kscript check` stays in proportion to its file

`package-growth` failed on six `check.*` cases after the unused code warnings ([lang#455](https://github.com/orimovo/kscript-lang/pull/455)).

| Cost | Cause | Now |
| --- | --- | --- |
| Per declaration, the whole set of names | `extend` of a sorted set in `shown` | A hash set |
| Per name, parameter or `else`, the whole file | Linear searches of words and tokens | Binary search |
| Per diagnostic, the whole file | `codes::enrich` read the file and counted its lines again | `enrich_all` keeps both for the list |
| Per warning, the whole file and every `allow` | `lint::allowed` | Line starts, and the allows of that line only |

`check.constants` left [known.json](../benchmarks/growth/known.json). `check.allowed` is a new case for the `allow` comments.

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
| `lint::`, `lsp::`, `mistakes::`, `diagnostics::`, `worker::`, `docs_drift` | 151 passed |
| `tools/growth.py --only '^check\.'` | passes |

Not run here: Linux instruction counts (CI), Windows, the library tests.
