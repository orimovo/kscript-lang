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

| Step | If it comes too early or too late |
| --- | --- |
| 1. An administrator runs `bash tools/publisher_key.sh` from the branch `feat/require-signed-releases` of kscript-libraries | From here to step 4 no KScript release can be made, from main as it was either. After step 2 instead: that publish job fails. Then use **Re-run all jobs**, because a second attempt of that job alone names another tag |
| 2. Merge that branch. Its run on main publishes the first signed catalogue | main as it was signs too, once the key exists |
| 3. Merge the branch of this change | After step 4 instead: every full CI run fails, because four installer tests of main count the files of an unsigned catalogue |
| 4. Raise `catalogue.json` to the signed catalogue | Earlier there is none. A release refuses an unsigned one |
| 5. Release KScript | Earlier it stops in its first job |

⚠️ Setup refuses an unsigned catalogue over a signed one. Uninstall first to go back to 0.16.0 or earlier.

**Security review**

| Found | Now |
| --- | --- |
| The publish job merged everything that the native builds left behind into the catalogue's folder, before signing. A build script of one of their dependencies could replace the libraries, and the job signed the result | It takes the twelve programs by name. `tests/registry.py` of kscript-libraries plants a catalogue |
| `publisher_key.sh` stored the key first. A failure after that left a key that nothing matched, and the next run refused because a key existed | It checks administrator rights on both repositories first and stores the key last, so the same command repairs it |
| `GH_HOST` could send the key to another host. An exported variable `seed` passed it on to `gh` | It names github.com, and only the signing program gets the key |

**Open**

- An index that the publisher did not sign still sets the lowest tag that setup accepts. When a leaked key signed a very high tag, that installation refuses the update to the new key until KScript is uninstalled.
- A released CLI accepts a signed preview catalogue as well as a stable one.
- The signature does not cover the KScript program. Setup checks that by SHA-256.
