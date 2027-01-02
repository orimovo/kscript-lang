# Gaps of the samples that the libraries closed

The cut of 0.25.0 takes the newest signed catalogue. With catalog/1430.1 seven test files of the samples did better than recorded, so the samples test stopped the release. The pin is raised here, and the rows follow.

| Row | Library | Now |
| --- | --- | --- |
| A-6 | kscript/graph | `for x in graph` walks the nodes. `x in graph` is still a gap |
| A-12 | kscript/money | `allocate` gives the unit left over to the largest fraction |
| A-39 | kscript/mask | `mask.circle(1)` takes four cells |
| A-56 | kscript/test | `test.near` says `within X of Y` |
| A-58 | kscript/terminal | `progress` ends with one line when output is piped |
| A-154 | kscript/money | Rates imply no third pair: NoRate, which is row A-130 |
| B-40 | kscript/cache | 500 new keys on a full store of 256 take about 196,000 steps, 4,168,528 before. On a store of 64 they take 172,000, so the cost hardly grows with the entries. The budget is now 392,000: the goal of 104,000 was twice the cost of a put before the store kept an order. What stays on purpose is in `plans/sample-decisions.md` |
| B-55 | kscript/markdown | The name of a language is matched whatever its case. The rest is still a gap |

Check: `python3 -B tools/samples.py inventory --check` and `python3 -B tools/samples.py native --kscript KSCRIPT`.
