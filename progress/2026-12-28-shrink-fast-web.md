# Fast-built web programs are smaller again

28 December 2026. The libraries `cost` job failed on the size of fast-built web
programs and on the health request of the starter. No budget or baseline changed.

## Cuts

| Cut | Cost |
| --- | --- |
| The GNU template packs its relocations (`-z pack-relative-relocs`), as musl does | None measured. It needs glibc 2.36, which [built programs](../docs/install.md) need already |
| A written map compares up to 32 keys one by one, also with an index (`SCAN` in `src/maps.rs`, 12 since the follow-up) | A missed key in a map of 9 to 32 keys is compared with each |

Keys are unique, so the search finds the same place with or without the index.
Order, errors and memory charges are as before.

## Before and after

`python3 -B tools/deployed.py --kscript target/release/kscript --backends fast`
with a compiler built with `KSCRIPT_FAST_TARGET=x86_64-unknown-linux-musl cargo
build --release --features host,mcp,fmt,lsp,debug,ide,fast-build --bins`, and
the catalogue of kscript-libraries main (3e77f178). Linux x64. Before is
lang main with the GNU padding change of #581.

| Figure | Baseline | Limit | Before | After |
| --- | ---: | ---: | ---: | ---: |
| Size in bytes | 2,005,864 | 2,206,450 | 2,189,368 | 2,122,216 |
| Starter health, instructions | 205,299 | 225,828 | 224,636 | 218,813 |

Tried and left out: `opt-level=3` and link-time optimisation of the image each
save about 1,000 instructions, and cost 12 to 47 KB or 4% of the start.

The job measured 229,685 instructions where this machine read 224,584, so about
224,000 is expected there, 1,800 under the limit. That is not room for
another 5,000 instructions of features.

Also: `script.dir` of a built program on a network share is `\\server\share\...`
and not `UNC\server\share\...`.

## Follow up

- Native builds are over the start and size limits on main too. Only the
  competition workflow compares them.
- The `malloc_trim` at the end of every request costs about 1,000 instructions.
  Skipping it failed the body order check, so it stays.
- Checked on Linux only: maps, memory and language tests, clippy, the warnings
  gate, `tools/check.py`.
