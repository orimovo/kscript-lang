# The catalogue with bytes and files

`catalogue.json` names `catalog/568.2`, the first catalogue whose libraries read, write, send and receive bytes.

- Five examples in `docs/http.md`, `docs/mail.md` and `docs/storage.md` were marks for later. They are checked now, so `FRAGMENT_CEILING` falls from 43 to 38.
- The documentation test locks each example that gets rights, and gives `kscript/client` the right to write where the example downloads a file, as the chapter tells the reader.
- `site/kscript.lock` names `kscript/io` 0.3.0.

Checked with `catalog/568.2` on macOS arm64: `docs_drift` (7 tests), `tools/test_docs_site.py`, `tools/test_site_samples.py`, `tools/check.py`.
