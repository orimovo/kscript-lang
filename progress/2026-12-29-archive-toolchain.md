**29 December · Match archive dependency caches.** The [Windows host
Preflight](https://github.com/orimovo/kscript-lang/actions/runs/52495473967/job/162403920756)
used a different Cargo cache from [CI](https://github.com/orimovo/kscript-lang/actions/runs/52495260355/job/162403317640)
for the same archive identity. Only CI set `RUSTUP_TOOLCHAIN`. CI had an exact
dependency hit while Preflight fell back to an older lock digest. Share the
existing minimal hosted installation and Linux musl target selection. Leave
the compiler version, test flags, archive checks and shared runner setup intact.

[Windows host Preflight](https://github.com/orimovo/kscript-lang/actions/runs/52496812076/job/162408420917)
now restores the full CI key for the same archive, but still took 4m32s.
Linux and macOS default keys also matched CI. Neither had a current cache
because their only writer was the host producer that skips the cache for
Scurry. Let their default producers write on local builds on main. Verify
the first successful save and subsequent PR restore after merge.

Both regressions failed before the respective changes. All 13 tests passed with
`python3 -B -m unittest discover -s tools -p test_archives.py`. Actionlint and
`bash -n tools/archive_toolchain.sh` passed.
