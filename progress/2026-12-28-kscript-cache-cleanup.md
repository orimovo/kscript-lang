# Cache cleanup in KScript

28 December 2026. No language change. `tools/cache_cleanup.py` is now
`tools/cache_cleanup.kscript`, which decides, and `tools/cache_cleanup.sh`, which
lists and deletes with `gh`. `tools/kscript_tool.sh` runs it with KScript
v0.18.0: the archive is downloaded once and its pinned SHA-256 is checked on
every run. The same script is in kscript-libraries.

`tools/test_cache_cleanup.py` has the same assertions and runs the tool, so
`tools/check.py` now needs `bash`, `curl`, `unzip` and, for the first run, the
network.

Checked on Linux x64: the four tests, a planted fault (a replaced version is
kept), which fails one of them, the shell script against a stand-in `gh`, and
`tools/check.py`. Not checked: macOS, Windows and a run against GitHub.

## Left

| Tool | Why it stays Python |
| --- | --- |
| `quick_tests.py`, `service_inputs.py`, `archive_key.py`, `nextest.py` | Run before any build |
| `failed_tests.py` | Reads XML, which needs a library |
