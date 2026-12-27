# A warning fails CI

27 December, branch `fix/warnings-gate`.

- `RUSTFLAGS: -D warnings` in `quick.yml`, `tests.yml`, `ci.yml`, `prebuild.yml` and `docs-site.yml`, so also on macOS and Windows where those build. `tools/debian12.sh` hands it into its container.
- The lint job also runs Clippy for the default features, `fast-build`, `fmt`, `parallel-exec,host`, `host,fast-build`, `stats_alloc`, `ide` and `host,mcp,lsp,debug`. Linux only.
- `KSCRIPT_TEST_DENY_WARNINGS` makes a debug CLI pass `-D warnings` to rustc, so every built program in the tests is checked. A release CLI does not read it.
- Not covered: `release.yml`, `compatibility.yml`, `coverage.yml`, `competition.yml`.

No permission or secret step moved. Added time: one Linux job, the lint job, takes about 4 minutes more (238 s here for the eight Clippy runs). No new job. Release binaries are unchanged: the only source change is behind `debug_assertions`.
