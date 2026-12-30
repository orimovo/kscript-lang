# Release pin catalog/1391.1, the first with the lists of versions

`catalogue.json` is raised to `catalog/1391.1`, chosen by
`tools/catalogue.py release`, so that the full run tests the libraries that the
coming release takes. `site/kscript.lock` did not change. The installers keep
their own pins, which a release moves.

Its signed index names `kscript-packages-v1.json`, `kscript-withdrawn-v1.json`
and `kscript-rights-v2.json` beside `kscript-rights-v1.json`, and a `kscript`
with the publisher's key reads them beside itself:

- `tools/starter_upgrade.py` copied only `rights-v1`. It now takes each list of
  `catalogue.LISTS` that the index names, for the new build and for a released
  archive. An archive that names rights only, as 0.22.1 does, still works.
- `tests/installer/smoke.py` expected the lists of an installation by a build
  without a key, which setup removes.
