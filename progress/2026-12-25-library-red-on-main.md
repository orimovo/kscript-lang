# A library that main breaks stops no other compiler change

A28 step 1. kscript-libraries releases against the newest KScript release, so its main can be red with compiler main.

| Change | Detail |
| --- | --- |
| `tools/ecosystem.py --base DIR` | After a failure it builds that checkout and runs the part again. The same failure there is excused |
| The same | A script: same first code and exit status. A test case: same file, name and code. A list that ends early: never |
| Clean copy | The second run uses the libraries as they were before the first |
| `ci.yml` | Passes the base commit of the pull request or queue run |
| Push and nightly runs | Unchanged: red, and the nightly run opens the issue |

Limit: while a script is red on main, any new fault in it is not seen.

Run: `python3 -B tools/test_ecosystem.py`.
