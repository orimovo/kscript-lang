# The site lock and one example after catalog/724.2

| Change | Why |
| --- | --- |
| `site/kscript.lock` | `kscript/io` 0.4.1 to 0.5.0 and `kscript/view` rc.8 to rc.10. Both only add to the library; neither adds a capability or a dependency |
| `docs/testing.md`, `tests/docs_drift.rs` | The `test-app` example waited for 0.1.4. It is checked now, as the test file it is |

Check: `tools/test_docs_site.py`, and `docs_drift::` with `KSCRIPT_CATALOG` set to the new catalogue. Refresh a lock with `tools/docs_site.py --refresh-lock`.
