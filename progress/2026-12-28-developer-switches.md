# Watch, timings, a trace file and a worker beside the site

28 December. Parity rows 15-011, 14-111, 14-112, 14-113, 05-041, 10-067, 10-081 and 15-085. All of it is in the developer CLI.

## What changed

| Switch | Does |
| --- | --- |
| `run --watch` | Starts the program again after each saved file, also while it runs |
| `run --timings` | Adds the time of load, compile and run, and now works with the options of a run |
| `run --trace FILE.json` | Writes the phases and up to 100,000 calls in the trace event format |
| `check --timings` | Says the time of load and compile |
| `serve --with-worker`, `--with-scheduler` | Keeps `kscript worker` and `kscript schedule` beside a developed site |

A running site needed no switch: it already writes a line with the time of each local request while developing. A test now holds that.

The two processes of `serve` get only the options of `serve` that give a right or name the project (`GRANTS` in `src/dev_run.rs`), in the project's folder, in a development environment. They end when `serve` does: their input closes. `src/worker.rs` and `src/schedule.rs` are unchanged.

In a developer build no parameter of `main` can be named `trace`, `watch`, `withWorker` or `withScheduler`. The production command does not take the switches and still allows these names.

## A fake that answers from a function (11-039)

`test.replace` takes one function of a package: `answers` of `kscript/ai`, which the library asks before each question and whose result it adds to the fake of the provider. It gives no right: the result reaches `ai.fake` only, which the application can already script, and the provider refuses it where a real model is set up. It is worked out in `Compiled::replaceable` (`src/compiler.rs`), in builds with the test runner only. Test: `only_the_answer_hook_of_the_ai_library_is_replaced_among_packages` in [test_abilities.rs](../tests/test_abilities.rs).

The row stays Partly until `kscript/test` with `replace` is released (kscript-libraries #351).

## Size

`cargo build --release --features host,fast-build --bin kscript`, Linux x64: 14,615,272 bytes on the base, 14,615,256 with the change.

## Checks

`cargo test --locked --features host,mcp,fmt,lsp,debug,ide,fast-build --test it -- dev_run:: worker:: schedule:: cli:: test_runner test_abilities:: timings_name`, clippy with `-D warnings` for the developer and production feature sets, `python3 -B tools/check.py`.

Not run: macOS, Windows, Ctrl+C by hand at a terminal.
