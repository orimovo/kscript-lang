# The developer setup fits its download limit again

**Failure.** `package-x64 / package-install` on main: `Oversized kscript-setup-linux-x64-dev`. The installers and `kscript update` of released copies refuse a setup over 32 MiB, so the limit stays.

**Cause.** The CLI carries each runtime template whole, and every addition to the language grows all of them. Linux x64 carries the most. The CLI in the dev artifact went from 28,132,888 to 30,600,376 bytes in one evening.

**Change.** A template with a larger program slot is kept as what differs from the smaller one (`src/template_delta.rs`): `medium` and `large` from `small`, `host-large` from `host`. The files a build writes are unchanged.

**Measured.** linux-x64, the CI profile: CLI 24,479,856 bytes, setup 29,359,656 of 33,554,432.

**Check.** `a_derived_template_is_the_one_that_was_built` compares every derived template with the built one, byte for byte. `tests/installer/smoke.py` on the packaged setup: 23 tests, 1 skipped (Windows PATH).

**Gap.** About 4 MB are left, and the templates still grow with the language. Other platforms were not measured.
