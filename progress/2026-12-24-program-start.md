# A built program starts with less work

The raise to catalog/576.1 was over the limit for startup: `kscript/http` reads forms with files now, so a web application carries 3,880 instructions instead of 2,474, and 548 constants instead of 394.

## Where it came from

| Finding | |
| --- | --- |
| Reading the program | On arm64 986,000 instructions for the starter, with the ones that free it again |
| Texts | Each constant and each part of a rule was checked and copied by itself |
| Lists of locals | One allocation for each of 96 |
| Workers and helper threads | Each read the whole program again, and kept it |
| Workers in the check | One. `--workers` has the default 1, and nothing asks the machine. So sharing helps servers with more workers, not the figure of the check |

## What changed

| Change | Reading the starter, arm64 |
| --- | ---: |
| Before | 986,280 |
| The image is one piece of text and then 32-bit words. An instruction and its first index are one word. Text is checked once | 444,916 |
| Constants, rules and lists of locals point into the image or lie in one list | 297,342 |

One program for all threads replaces the copies. The types allow it because the texts are `&'static str` in the runtime. The compiler keeps its own types.

## Figures

x86-64 musl on GitHub, libraries of catalog/576.1. Before is main `bce8fb84` with the request work (kscript-libraries run 51691141073, which has the newest libraries). After is run 51691730078.

| Application | Figure | Old baseline | Before | After | Change |
| --- | --- | ---: | ---: | ---: | ---: |
| starter fast | startup | 924,940 | 1,090,574 | 745,038 | −31.7% |
| starter fast | start and one health | | 1,282,786 | 929,723 | −27.5% |
| starter fast | request health | 205,299 | 192,212 | 184,685 | −3.9% |
| starter fast | request page | 439,837 | 366,752 | 354,618 | −3.3% |
| starter fast | peak KiB | 3,772 | 4,052 | 3,892 | −3.9% |
| issues fast | startup | 951,958 | 1,073,869 | 724,176 | −32.6% |
| issues fast | start and one html | | 1,409,304 | 1,044,304 | −25.9% |
| issues fast | request html | 339,959 | 335,435 | 320,128 | −4.6% |
| issues fast | request template | 1,013,297 | 860,511 | 824,446 | −4.2% |
| issues fast | request json | 275,565 | 265,848 | 254,909 | −4.1% |
| issues fast | peak KiB | 3,860 | 4,116 | 3,956 | −3.9% |

Workers, macOS arm64. The instructions count the kernel too. Smallest of 7 starts and of 3 for memory.

| Starter | Start and one request | Footprint |
| --- | ---: | ---: |
| 1 worker | 23,420,258 → 22,995,583 | 1,840 → 1,824 KB |
| 4 workers | 26,470,682 → 23,375,980 | 2,608 → 1,968 KB |
| 8 workers | 30,460,476 → 24,275,824 | 3,600 → 2,160 KB |

The Linux command (`--features host`, musl) went from 3,615,184 to 3,616,304 bytes: +1,120.

## What is checked, and when

Everything as before, and before anything runs: lengths, counts, UTF-8, instruction numbers, flags, patterns, rules, and that nothing is left over. New: an instruction without an index may not bring one, and a program of plain outputs is read whole before it prints. Not checked, as before: whether an index points at something. Such a program can still end with a panic. Only the compiler writes images.

`tests/fast_build.rs` damages three programs (plain outputs, no host calls, host calls) in up to 16 ways. All end with `KS_IMAGE` and without output.

## Not done

- `memory::workers` still counts a program for each worker, so a small budget starts fewer workers than would fit now.
- Native programs did not change.
