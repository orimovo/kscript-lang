# Every release checks who signed its libraries

24 December. The signature check existed, but no key did, so every release accepted an unsigned catalogue.

| Where | Now |
| --- | --- |
| `release.yml` | Stops before any build when `KSCRIPT_CATALOGUE_PUBLIC_KEY` is missing or malformed, or the pinned catalogue is unsigned. Each developer CLI must contain the key, on every system |
| `compatibility-publish.yml` | Once a key is set, never proposes an unsigned catalogue |
| `tests/signed_catalogue.py` | New. Builds the CLI with a throwaway key. Refused: no index, no signature, another key, a change after signing, an index for something else, a catalogue named by `KSCRIPT_CATALOG` |
| kscript-libraries, `feat/require-signed-releases` | No unsigned route. `tools/publisher_key.sh` makes the key and stores it on GitHub |

**Order**

1. An administrator runs `bash tools/publisher_key.sh` in kscript-libraries.
2. The next catalogue is signed. Raise `catalogue.json` to it.
3. Release KScript.

⚠️ Setup refuses an unsigned catalogue over a signed one. Uninstall first to go back to 0.16.0 or earlier.

**Open**

- A released CLI accepts a signed preview catalogue as well as a stable one.
- The signature does not cover the KScript program. Setup checks that by SHA-256.
