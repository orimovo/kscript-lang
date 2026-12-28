# The temporary folder and the computer's names (01-097)

`os.temp`, `os.user` and `os.machine`, for the application's own files and only with `--read-computer`. `os.name` and `script.dir` still need no grant. The right also works with `kscript test`, `debug`, a built program and `serve`. A package gets no such fact, so pass it the value.

`os.user` is what `USER`, `LOGNAME` or `USERNAME` says, so it is not proof of who runs the program. `os.machine` calls `gethostname` on Unix, a few lines of unsafe code in `meter`, which need its independent review. On Windows it is `COMPUTERNAME`.

Row 15-163 was already built and is re-marked. 15-176 is built too but stays partly: no test runs `update --force`. For 15-163, `make app --api --database mariadb --docker` was run with the pinned catalogue; no container or server was started.

## Checks

`cargo test --test it language::the_computers language::the_system`, `python3 -B tools/check.py`, clippy.

Review found two places that refused a right that was given: a test file of `kscript test --read-computer`, and every worker of a site but the first, with the thread of `log.send`. Both have a test now.

## Not verified

macOS and Windows.
