# A type on a json block (parity 14-108)

28 December, branch `feat/fence-types`. ```` ```json Repo ```` reads the block as `Repo`
([language](../docs/language.md#a-block-read-as-a-type)).

## Verified

- `tests/typed_blocks.rs`: VM and built program give the same output; `check` refuses
  eleven blocks that do not fit, with code and span; no constant, default or other label.
- `tests/lsp.rs`: definition, rename and completion on the fence line.
- Size: see [performance](../docs/performance.md). A built program does not change.

## Gaps

- A type with `tidy:` is only checked when the program runs, and a `check:` function
  never runs in `kscript check`.
- A failure names the path and points at the type, not at the key inside the block.
- The editor gives the type on the fence line no semantic token. The grammar colours it.
