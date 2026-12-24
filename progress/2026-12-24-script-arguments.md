# Script arguments, exit codes and the message of an uncaught throw

Unreleased; every profile. Closes rows 01-008, 01-009, 01-011, 01-052, 05-008, 14-120, 15-005 and 15-013 of the [parity audit](../plans/parity/README.md). Rules: [arguments](../docs/language.md#script-arguments), [exit code](../docs/language.md#exit-code), [uncaught errors](../docs/errors.md#uncaught-errors). Guards: [security](../docs/security.md#script-arguments).

| Before | Now |
| --- | --- |
| `main` with parameters was `KS_SIGNATURE` | Its parameters take the words typed after the file, checked before any code runs. `--help` is made from them |
| Extra words gave a general usage error, or in a built program were ignored | `KS_USAGE` with `reason`, `argument` and `needs`, exit code 2, the same in the CLI and in built programs |
| The exit code was 0, 2 or 3 | A `main` that returns `int` chooses 0 to 255. Another number is `KS_EXIT` |
| An uncaught `throw` showed its place, not its message | The person who runs it sees the message, the file and line, and up to 16 callers |
| `throw "text"` could not be caught | It has the type `Error` |
| A built program printed a function number | It prints `file:line in function` for a `throw`. Other failures still print the number |

⚠️ Behaviour changes

| Change | Who notices |
| --- | --- |
| A built program refuses words it does not know | A start script that passes unknown options. They were ignored without host calls and `KS_GRANT` with them |
| `throw "text"` reaches `catch` and `finally` | Code that relied on it to stop the program |
| `main(): int` sets the exit code | A script whose `main` already returned an `int`, which was ignored |
| A built program that can throw holds file and function names with line numbers | Whoever ships a program and counts its names as private |

| Evidence | What it covers |
| --- | --- |
| [`tests/script_arguments.rs`](../tests/script_arguments.rs) | Every rule with `kscript FILE`, `kscript run FILE` and a built program, and generated Rust for the main cases |
| [`tests/io.rs`](../tests/io.rs) | A visitor and the log of a service never get the message |
| [`tests/debug.rs`](../tests/debug.rs) | `args` of a debugger launch |

| Checks on macOS arm64 | Result |
| --- | --- |
| `cargo test --features host,lsp,fast-build --test it`, in four parts | 1,194 passed on main at `40046c79` |
| `cargo test --features host,lsp,fast-build --bins` | 334 passed |
| `cargo test --no-default-features --test it -- script_arguments:: entry:: diagnostics:: errors::` | 47 passed |
| `cargo test --features host,ide,fast-build,debug,mcp --test it -- docs editor debug:: llm agents help terminal quickstart script_arguments::` | 96 passed |
| `cargo test --features host,ide,lsp,fast-build,debug,mcp --test it -- commands:: discovery:: lifecycle` | 28 passed |
| `cargo clippy` with `--all-targets --all-features` and with `--no-default-features` | Clean |
| `python3 -B tools/check.py` | Passed |
| Heap calls and bytes of the 11 gated VM workloads (`tools/performance.py`) | Equal to main at `2d5735e5` |
| Production CLI, x64 musl with `rust-lld` | 2,992,152 to 2,985,784 bytes at `2d5735e5`, [after trimming](../docs/performance.md#trimming-the-cli-without-slowing-it). At `40046c79` main has 2,993,592 and this branch 2,988,088. The cap stays 3,000,000 |

| Not done | Why |
| --- | --- |
| Linux and Windows runs, CI bytes and peak RAM | Left to CI |
| File and line for failures other than a `throw` in a built program | They keep the function number |

The independent security review is done, with nine findings fixed: `ARGS-1` in the [scratch pad](../SCRATCHPAD.md).
