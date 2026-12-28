# Shell history file

- `shell_history` is opened only as a plain file, never through a link, and set to mode 600 also when it was there already. Control characters, U+0080 to U+009F among them, are dropped when typed and when read back.
- Checks: `--bin kscript shell::line` and the shell tests on Linux. macOS not run.
