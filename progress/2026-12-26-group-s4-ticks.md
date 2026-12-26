# Group S4: parity ticks in one change

A row is ticked only when its feature was on main of kscript-lang (`bd80185f`) or kscript-libraries (`17f8a6c2`) on 26 December. The totals in `plans/parity/README.md` were counted by script.

| Pull request | In this change | Left out, and what it waits for |
| --- | --- | --- |
| #409, #410, #413 | Whole | - |
| #418 | 09-043, 09-048, 09-052, 09-056, 09-061, 09-062, 09-063, 09-069, 09-076, 09-079, 09-080, 09-081 | 08-071, 09-006, 09-021, 09-022, 09-033, 09-084: libraries#213 |
| #423 | 09-127, 09-128, 15-122, the search server part of `docs/full-text-search.md` | 09-119, 09-120, 09-121, 09-122, 09-124, 09-125, the `Book->search` text in `docs/full-text-search.md` and `docs/database.md`: libraries#216 |
| #424 | 01-095, 02-023, 02-025, 02-029, 02-031, 07-080, 15-067 | 02-051, 02-052, 02-058, 02-059, 02-060, 02-065, 02-067, 02-119, 04-068: libraries#221 |
| #425 | Nothing | 03-084, 10-007, 10-012, 10-028, 10-040, 10-043, 10-045, 10-050, `docs/cache.md`, `docs/queues.md`: libraries#222 |
| #428 | Nothing | 11-056, 01-093, 04-029, 04-031, 04-032, 04-043, 04-045, 12-021, 12-071, 12-074, 12-075: libraries#223. 12-056, 12-069: libraries#224 |

What is left out stays on the branch of its pull request. Those branches were not merged here, so they can still be merged with the library change they wait for.

| Check | |
| --- | --- |
| Each ticked row | The test files and test names it gives, and the calls it shows, looked up on kscript-libraries `17f8a6c2`. The tests were not run |
| The search server example | Ran on KScript `bd80185f`, macOS arm64: it builds and stops only because no server listens |

#413 also changes one compiler message (`src/compiler.rs`, with a test in `tests/typed_blocks.rs`).
