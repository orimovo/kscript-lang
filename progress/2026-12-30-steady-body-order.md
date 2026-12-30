# A steady body order in the cost check

`body order` of `tools/deployed.py` failed a library release at 1.5 (limit 1.35) for a program of the same size as the run before. The limit, the number of runs and the number of requests are unchanged.

## What varied

| Cause | Effect |
| --- | --- |
| glibc copies with `rep movsb` when the addresses suit it, and Cachegrind counts one instruction for each byte of that | Where buffers land differs from run to run, so one count of the same program could be twice another |
| The network splits a body in its own way | A step of about 5,500 instructions for each request, the same for every size, in the whole of a run |

## Change

| Change | Why |
| --- | --- |
| Body counts run with `rep movsb` and `rep stosb` turned off (`GLIBC_TUNABLES`) | The count follows the work. No other figure changes |
| Bodies of 224, 448 and 896 KiB, were 64, 128 and 256 KiB | The step of the network is small beside the work |

## Measured

Linux x64 glibc, the starter built with `--fast`, valgrind.

| Measure | Orders |
| --- | --- |
| Before, 30 rounds of one program | 0.92 to 1.59, median 1.36 |
| After, 25 rounds of one program | 0.92 to 1.05 |
| After, with a fault put in: the body is copied again for each 4, 16 or 64 KiB of it | 1.95 to 2.02, each of them fails |

```sh
python3 -B -m unittest discover -s tools -p test_growth.py
python3 -B tools/deployed.py --kscript target/release/kscript --backends fast
```

Not run: macOS, where the setting does nothing, and the job on a CI runner.

## The size of a built program

⚠️ The `bytes` figure of a `--fast` program is at +9.6% of its baseline, of 10% allowed: 8 KB are left. No baseline is changed. A `--fast` program is a ready-made runtime with room for the program in it, so the figure measures the runtime alone and no library.

| Starter, x64 | Bytes |
| --- | ---: |
| Compiler `133c597b` (the baseline), Rust 1.91.1 | 2,005,880 |
| The same source, Rust 1.95.0 | 1,937,368 |
| Main `4ded007`, Rust 1.95.0 | 2,198,464 |

The source added 261,096 bytes, of which the newer toolchain hides 68,512. By module, from builds with names kept: `system` +88 KB, `vm` +22 KB (with `Program::execute_in` +65 KB as the largest function), `log` +23 KB (new), `words` +19 KB, `shared` +18 KB, `domain` +15 KB, `disk` +14 KB, `ahead` and `refinement` +12 KB each.
