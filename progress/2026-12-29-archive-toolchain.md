**29 December · Match archive dependency caches.** The [Windows host
Preflight](https://github.com/orimovo/kscript-lang/actions/runs/52495473967/job/162403920756)
used a different Cargo cache from [CI](https://github.com/orimovo/kscript-lang/actions/runs/52495260355/job/162403317640)
for the same archive identity. Only CI set `RUSTUP_TOOLCHAIN`. CI had an exact
dependency hit while Preflight fell back to an older lock digest. Share the
existing minimal hosted installation and Linux musl target selection. Leave
the compiler version, test flags, archive checks and shared runner setup intact.

The regression failed before the change. All 13 tests passed with
`python3 -B -m unittest discover -s tools -p test_archives.py`. Actionlint and
`bash -n tools/archive_toolchain.sh` passed. Compare the Windows host cache
keys on the next Preflight to verify the hosted effect.
