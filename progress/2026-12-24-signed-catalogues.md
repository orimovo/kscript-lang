# Every release checks who signed its libraries

24 December. The signature check existed, but no key did, so every release accepted an unsigned catalogue.

| Where | Now |
| --- | --- |
| `release.yml` | Stops before any build when `KSCRIPT_CATALOGUE_PUBLIC_KEY` is missing or malformed, or the pinned catalogue is unsigned. Each developer CLI must contain the key, on every system |
| `compatibility-publish.yml` | Once a key is set, never proposes an unsigned catalogue |
| `tests/signed_catalogue.py` | New. Builds the CLI with a throwaway key. Refused: no index, no signature, another key, a change after signing, an index for something else, a catalogue named by `KSCRIPT_CATALOG` |
| kscript-libraries, `feat/require-signed-releases` | No unsigned route. `tools/publisher_key.sh` makes the key and stores it on GitHub |

**Found by rehearsing a signed release, and fixed**

| Would have happened | Now |
| --- | --- |
| `kscript update` keeps the installed catalogue. Every developer installation up to 0.16.0 has an unsigned one, so the update to the first signed release would have failed | An update brings its own signed catalogue when this publisher did not sign the installed one. The same rule covers a replaced key |
| Setup refused to change a signed developer installation to production, which has no catalogue | Production skips the rollback check |
| The first signed release would have failed while packaging: two installer tests counted files as if nothing were signed | They count the signed files |
| Every full CI run would have failed once `catalogue.json` named a signed catalogue | The installer tests know that a CLI built from source keeps no index |

**Order**

1. An administrator runs `bash tools/publisher_key.sh` in kscript-libraries.
2. The next catalogue is signed. Raise `catalogue.json` to it.
3. Release KScript.

⚠️ Setup refuses an unsigned catalogue over a signed one. Uninstall first to go back to 0.16.0 or earlier.

**Open**

- A released CLI accepts a signed preview catalogue as well as a stable one.
- The signature does not cover the KScript program. Setup checks that by SHA-256.
