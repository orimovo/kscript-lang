# KScript's own downloads take the named proxy and certificate file

2027-01-01. Second half of the shared download. The owner agreed that a download of KScript
itself may trust a certificate file that the person names, as the installer does.

| Before | After |
| --- | --- |
| `releases.rs` ran curl with an empty environment and followed a redirect to any HTTPS host | It uses `download.rs`: the six names, three tries, the host list and one sentence for a failure |
| `kscript update` on Unix ran `update.sh` with an empty environment | The six names that are set go on, and curl says nothing of its own |
| `install.ps1` under `update` read `CURL_CA_BUNDLE` only | `update` gives it the chosen file of either name |
| `kscript update` ignored `KSCRIPT_NO_DOWNLOADS` | It stops |

A redirect to another path of the same host is followed, also written as a path alone, so that the
repository can be renamed. Its name stands in one place in `releases.rs`.

`api.github.com` is allowed for the release list of `kscript version` and for nothing else.
The time limit of each download of `releases.rs` is what it was, now for all tries together.

Checked on Linux: the unit tests of `download`, `named`, `releases`, `versions`, `update`, `chrome`
and `programs`, `tests/downloads.rs`, `tests/own_program.rs`, and clippy for the developer,
`host` and minimal feature sets.

Open: `update.sh` and the installers have no host list; curl follows any HTTPS redirect there.
