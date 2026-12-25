# Train: starters and accounts joined

Where the two branches allowed different things, the stricter one holds.

| Choice | Now |
| --- | --- |
| `kscript make auth` gave packages and rights without a question; every other generator asks | ⚠️ It asks too. In a script add `--add`. Test: `make_auth::an_empty_project_gets_pages_packages_and_a_program` |
| Production and `--service local` | Refused however it is chosen, also by a launch setup that extends it |
| Accounts of the local service | For this computer only: `--listen-public` is refused |
| `identity.sqlite` | Only for a project with `kscript/auth`. A link or a file of somebody else is refused |

Run: `python3 -B tools/check.py`, clippy with all features, and `cargo test --test it` for `make_auth`, `local_service`, `make`, `make_fields`, `make_sample` and `help`. The full runs are on GitHub.
