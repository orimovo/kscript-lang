# A library that main breaks stops no other compiler change

A28 step 1. kscript-libraries releases against the newest KScript release, so its main can be red with compiler main.

| Change | Detail |
| --- | --- |
| `tools/ecosystem.py --base DIR` | After a failure it builds that checkout and runs the part again. The same failure there is excused |
| The same | Same package, check and code. A group of tests may fail no new case |
| `ci.yml` | Passes the base commit of the pull request or queue run |
| Push and nightly runs | Unchanged: red, and the nightly run opens the issue |

Limit: while a check is broken on main, a second fault of the same kind behind it is not seen.

Run: `python3 -B tools/test_ecosystem.py`.
