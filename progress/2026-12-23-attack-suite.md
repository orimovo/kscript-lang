# Attack suite for built applications

Tests and CI only, no behaviour change. [`tests/attacks/attacks.py`](../tests/attacks/attacks.py) builds one application with `kscript build`, starts it as deployed and sends it hostile traffic on loopback ([where it runs](../docs/ci-cd.md)).

| Group | Covered |
| --- | --- |
| HTTP | framing, sizes, stalled and reset connections, per-address limit |
| Sockets | Origin, upgrade headers, broken frames, frame floods |
| Input | JSON, typed bodies, patterns, runaway handlers |
| Output | escaping, headers, cookies, redirects, public files |
| Authority | host operations, imports, lock changes, command-line grants, minimal CLI |
| Data (`--service`) | bound SQL values, session rotation, CSRF proof and Origin |

Checked on macOS arm64 with `--targets build,native,vm --service PROVIDER --production CLI`: the results are the same for every target. Expected to fail: the memory budget case, until that work lands. CI gives the same results on Linux (with the static build), Windows and macOS. The `--service` cases ran on macOS only, until the compatibility job runs on main. PostgreSQL is not covered.
