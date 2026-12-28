# `script.dir` of a built program

28 December 2026. A built program gave the folder as Windows had started it,
which can be the short form of a name, so the optimised run of the tests failed
on Windows. It is now resolved as the folder of a script is. The strict rule in
[language.md](../docs/language.md) also says which routes it does not check.

Checked on Linux: the test of 01-097 and 01-098, `docs_drift`, `tools/check.py`.
Not checked here: Windows, where the failure was.
