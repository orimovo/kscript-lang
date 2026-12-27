# Host archive and documentation tests

Milestone 0, reproducible CI. The full host archive compiles only the CLI with Rust optimisation level 1. It retains overflow and debug checks. Each nextest process can still export the documentation independently. When both checks land on the same host shard they share a completed site, with no reuse between jobs. Descriptions and the quickstart run concurrently with the export.

On macOS arm64 with the pinned catalogue, the archived documentation signature, highlighting and MCP resource tests all passed in 10.5 seconds together. This measures the three cases, excluding compilation. Compare the full queue build and runner time with [the preceding candidate](https://github.com/orimovo/kscript-lang/actions/runs/52106334302) before attributing any overall saving.

Recheck with `python3 -B tools/check.py`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` and the host archive steps in [tests.yml](../.github/workflows/tests.yml). For a focused run, use a fresh empty `KSCRIPT_TEST_DOCS_DIR` and the nextest filter `test(=docs::host::library_pages_match_describe) | test(=docs_drift::kscript_blocks_are_coloured_from_the_editor_grammar) | test(=mcp::server::every_listed_resource_can_be_read)`. The default and release builds use their existing settings.
