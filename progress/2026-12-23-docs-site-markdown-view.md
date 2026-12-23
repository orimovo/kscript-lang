# Docs site builds with catalog/473.1

The `site` job in `docs.yml` failed with `KS_IMPORT` after #296: the pinned `kscript/markdown` (0.1.0-rc.6) imports `kscript/view`, which the staged site did not contain.

- `tools/docs_site.py` stages `kscript-view`.
- `site/kscript.json` declares it.
- `site/kscript.lock` is regenerated from catalog/473.1 (`kscript/html` 0.2.6, `markdown` 0.1.0-rc.6, `view` 0.1.0-rc.8).

## Checks

With `KSCRIPT_CATALOG` set to the fetched pin: `tools/test_docs_site.py` (failed before, passes now), `test_site_deploy.py`, `test_site_versions.py`, `docs_site.py`, `test_site_nginx.py` and `check.py`.

The `KS_RENAMED` site sample failures come from an old `kscript-libraries` checkout picked up by `test_site_samples.py`, not from the pin: with the pinned sources as `KSCRIPT_LIBRARIES` all samples compile. The `/docs/lib/component/` redirect target is present in a fresh build.

Not tested: the 8 live nginx cases (nginx is not installed here; CI runs them).
