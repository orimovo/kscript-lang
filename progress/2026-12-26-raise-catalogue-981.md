# What the raise to `catalog/981.1` needed besides the pin

| File | Change | Why |
| --- | --- | --- |
| `site/kscript.lock` | `kscript/markdown` 0.1.0-rc.8 to rc.11 | The site build checks the hashes of its packages |
| `site/deploy/kscript.json` and its command lock | `kscript/server` 0.5.2 to 0.6.0, which only adds `receiver` | The deploy plan refuses another source |
| `tests/docs_drift.rs`, `SERVICES` | `crypto` | The links example of the HTTP chapter needs `service` |
| `tests/docs_drift.rs`, `NEWER` | `client` from rc.10 to rc.11 | rc.10 was released without `client.fake` |

⚠️ `client.fake`, `client.reply`, `client.sent`, `test.run` and `test.check` are in the compiler and the [testing chapter](../docs/testing.md), and not yet in a catalogue. Their libraries half is the branch `feat/a16-test-calls` of kscript-libraries.

## Checked

| What | Result |
| --- | --- |
| The compatibility test list, `docs_drift`, `types_in_documentation`, `test_calls` against `catalog/981.1` | 274 passed |
| `tools/test_docs_site.py`, `tools/test_site_deploy.py`, `tools/test_site_samples.py` | pass |

The deploy plan passes the same environment names and programs as `docs.yml` gives it.
