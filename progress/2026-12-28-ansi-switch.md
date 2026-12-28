# --ansi and --no-ansi (15-018)

- `kscript --ansi` and `--no-ansi`, before the command, decide colour over `NO_COLOR` and `FORCE_COLOR`. In the compiler because it colours its own output.
- Left to do: tables cut to the terminal width, in kscript/console.
- Not done: `update --force` (15-176). Setup refuses the release already installed, and the installer test checks that it does.

Checks: clippy, `cargo test --test it -- help:: cli::`, `python3 -B tools/check.py`.
