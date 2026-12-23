# Release files for editors under `/v/`

Unreleased; release job and site only. FlowIDE can install native KScript from kscript.orimovo.co.uk ([addresses](../site/README.md#files-for-editors)).

| Part | State |
| --- | --- |
| Release | Publishes `kscript-ide.vsix` with its checksum. The publisher refuses developer archives that hold different ones |
| Site | Writes `/v/X.Y.Z/`, `/v/latest/` and `/v/index.json` from verified releases. nginx sends the programs to the GitHub release |
| `latest` | Native, once a release has the extension. 0.13.0 has none, so the next release is the first |
| C# | Files and addresses stay. FlowIDE from before native stays on C# until those files go |
| Checks | `python3 -B tools/test_site_versions.py`, `tools/test_docs_site.py`, `tools/test_publish_release.py` (Linux), `tools/test_site_nginx.py` (needs nginx, runs in CI) |
| Not run | A real release, a deployment |

⚠️ A release tag made by the release job starts no other workflow: GitHub ignores events from its own token. `docs.yml` has not run for `v0.13.0`. The production deployment waits for such a run.
