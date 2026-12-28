# The temporary folder and the computer's names (01-097)

`os.temp`, `os.user` and `os.machine`, for the application's own files and only with `--read-computer`. `os.name` and `script.dir` still need no grant. The right also works with `kscript test`, `debug`, a built program and `serve`. A package gets no such fact, so pass it the value.

`os.user` is what `USER`, `LOGNAME` or `USERNAME` says, so it is not proof of who runs the program. `os.machine` calls `gethostname` on Unix, a few lines of unsafe code in `meter`, which need its independent review. On Windows it is `COMPUTERNAME`.

Rows 15-163 and 15-176 were already built and are re-marked. For 15-163, `make app --api --database mariadb --docker` was run with the pinned catalogue; no container or server was started.

## Checks

`cargo test --test it language::the_computers language::the_system`, `python3 -B tools/check.py`, clippy.

## Not verified

macOS and Windows.
