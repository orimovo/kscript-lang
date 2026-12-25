# catalog/750.1, raised by hand

The compatibility job opened no pull request: the attack application cannot fit catalog/724.2 and 750.1 at once, so the job stayed red. [The record](../docs/ci-cd.md#catalog7501-was-raised-by-hand).

| Change | Detail |
| --- | --- |
| `catalogue.json` | 750.1, libraries `d7488d1a`, pinned with `tools/catalogue.py pin` |
| `tests/attacks` | The application passes no address. The harness writes `http.origin`. No attack removed. Added: other addresses on reading a session and signing in, and this computer's addresses on all three |
| `docs/testing.md`, `tests/docs_drift.rs` | The `kscript/clock` example is checked now, as the test file it is |
| `site/kscript.lock` | Unchanged: the four packages of the site did not change |
| `site/deploy` | Relocked with `tools/site_deploy.py --refresh-lock`: `kscript/server` 0.4.0 to 0.5.2. The deploy plans differ only in that the image also leaves out `.secrets` and `.kscript` |

Checked on macOS: all attacks with the service provider, `build`, `native` and `vm`, 132 pass. Two copies of the library with an origin check taken out, one for reading a session and one for signing in, are each caught.

To repeat: `tests/attacks/attacks.py KSCRIPT --catalog CATALOG --targets build,native,vm --service PROVIDER`, with the provider built from the libraries commit.

Open: somebody other than the author compares the tag, checksum and signature with the release. Linux and Windows run in compatibility.
