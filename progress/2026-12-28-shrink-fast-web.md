# Fast-built web programs are smaller again

28 December 2026. The libraries `cost` job failed on the size of fast-built web
programs and on the health request of the starter. No budget or baseline changed.

## Cuts

| Cut | Gain | Cost |
| --- | --- | --- |
| The GNU template packs its relocations (`-z pack-relative-relocs`), as musl does | 58,784 bytes, and 66,704 with the other changes | None measured. It needs glibc 2.36, which [built programs](../docs/install.md) need already |
| A written map compares up to 32 keys one by one, also with an index (`SCAN` in `src/maps.rs`, 12 since the follow-up) | 5,620 instructions for a health request | A missed key in a map of 9 to 32 keys is compared with each |

## Before and after

`python3 -B tools/deployed.py --kscript target/release/kscript --backends fast`
with a compiler built with `KSCRIPT_FAST_TARGET=x86_64-unknown-linux-musl cargo
build --release --features host,mcp,fmt,lsp,debug,ide,fast-build --bins`, and
the catalogue of kscript-libraries main (9a27ddcb). Linux x64.

| Figure | Baseline | Limit | Before | After |
| --- | ---: | ---: | ---: | ---: |
| Size in bytes | 2,005,864 | 2,206,450 | 2,212,952 | 2,146,248 |
| Starter health, instructions | 205,299 | 225,828 | 224,584 | 218,964 |

The job measured 229,685 instructions where this machine read 224,584, so about
224,000 is expected there, 1,800 under the limit.

The production command, built with `--no-default-features`, is 1,760 bytes
smaller: 3,117,176 to 3,115,416 (GNU, not the released static one).

Also: `script.dir` of a built program on a network share is `\\server\share\...`
and not `UNC\server\share\...`.

## Follow up

- Native builds are over the start and size limits on main too. Only the
  competition workflow compares them.
- The `malloc_trim` at the end of every request costs about 1,000 instructions.
  Skipping it failed the body order check, so it stays.
- Checked on Linux only: maps, memory and language tests, clippy, the warnings
  gate, `tools/check.py`.
