# Resting memory of `soak (fast:128)` jumps to about 28 MB

No change to the program, the test or a limit. The jumps are freed memory that glibc keeps, inside what the [memory budget](../docs/security.md#memory-budget) allows, and they are older than #364.

## Cause

A run that borrowed much gives pages back only when the process holds more than an eighth of the budget above what it counts (`Run::drop` in `src/memory.rs`). At 128 MB that is 12.8 MB, plus 8 MB of spare. A sample is therefore about 10 MB or up to about 29 MB, by where the allocator put the blocks of the last large requests.

| Question | Evidence |
| --- | --- |
| New with #364? | No. 38 of 59 `main` runs before it, from 23 December, had a sample above 20 MB (29.4 MB at most) |
| Timing? | No. Locally, nothing was given back in 5 s of idle after any sample |
| Kept by the program? | No. glibc had about 1 MB in use in high and low samples alike. `malloc_trim(0)` took the high samples of a build from before #364 from 26.6 to 11.6 MB |
| Allocator? | Yes. The musl build (`static:128`) rested at 3.1 MB at most in 132 runs |

## Not explained

- How often it happens differs between runs and commits. Locally on ARM64, 12 of 120 samples were high with #364 and 2 of 120 before it: too few runs to say that #364 changed it.
- Two runs of the unmerged branch `feat/scripts` rested at 37.1 and 42.0 MB (runs 51738158493 and 51723891887).
- One local run of 1f7a0a70 on Docker Desktop rested at 39.4 MB and left requests unanswered. The seven GitHub runs first compared lost none.

## Check again

The series is `restingMb` in the last `{"memory":…}` line of the `soak (fast:128)` job. It has every second round of 24.
