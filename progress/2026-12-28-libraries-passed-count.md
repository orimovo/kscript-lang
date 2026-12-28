# One lane's zero was the whole libraries count

28 December 2026. No language change. In [CI run
52245814602](https://github.com/orimovo/kscript-lang/actions/runs/52245814602),
`ci-ok` said `libraries: success, but no check ran` after hundreds of checks
had passed. The lanes of the `ecosystem` job share the output `passed`, which
keeps the last value given to it. The lane whose one script,
`tests/new_projects.py`, fails with and without a change wrote `0` and finished
last. A lane that writes `0` now gives the job no output, so the counts of the
others stay. When nothing passed anywhere the output is still empty and `ci-ok`
still fails.

The `libraries` job succeeded beside that failing script by design: a check that
fails without the change too does not stop it, and is named in the report and a
warning. That rule is unchanged, and `new_projects.py` still fails.

Checked: `tools/check.py`, which now holds the workflow line. That GitHub keeps
the other lanes' value when one gives none is its documented rule for matrix
outputs, not checked here by a run.
