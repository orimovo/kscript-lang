# Test abilities, step 1

Later steps, which add to what is below: [mock, time and servers](2026-12-28-test-abilities-mock-time-servers.md) and [started programs and the provider clock](2026-12-28-test-abilities-second.md).

Milestone 0. Owning rules: [rights for a test run](../docs/security.md#rights-for-a-test-run) and [programs that a test starts](../docs/security.md#programs-that-a-test-starts). Acceptance cases: [test_abilities.rs](../tests/test_abilities.rs), one for each refusal.

`kscript test` takes `--exec`, `--listen`, `--connect` and `--downloads`, all off by default. New host operations: `hostSleep`, `hostTestBuild`, `hostTestExec` and `hostTestCli`. The functions of `kscript/clock` and `kscript/test` that call them are a change in kscript-libraries.

This widens what a test run can be given, so it needs an independent security review before it merges. After the first review the rules for the programs that a test starts were tightened.

A program that runs too long is stopped with what it started, found by its parent. What had already lost its parent is not found.

Checked on Linux x64: the tests below, clippy with all features, `tools/check.py`, and by hand a CLI built without the `testing` feature, where `build`, `exec` and `cli` give `KS_TEST_ONLY`. Not checked: Windows, macOS and `--parallel` with a fixed `--listen` port.

```sh
cargo test --features host,mcp,lsp,debug,ide,fmt,fast-build --test it -- test_ clock_env process docs
cargo test --features host,mcp,lsp,debug,ide,fmt,fast-build --bin kscript -- calls::limits
```
