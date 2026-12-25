# Accounts joined with the third train

`feat/accounts-2` merged with `main` (bb9d4dcc) and, in kscript-libraries, with
`main` and `feat/train-3`.

| Rule after the join | Detail |
| --- | --- |
| `http.origin` | Needs `kscript/http` 0.3.0-rc.8 or 0.3.0-rc.14 |
| Reviewed adapters | rc.8 and rc.14 are added beside the others |
| Policy check | `origin` is checked as before, the other keys by `http::policy` |
| Local service | Refused by `heads_for_production` of `main`, which covers the check of accounts |
| Local account mail | Written as `accountMail`, so `mail` stays unset |

Checks: `cargo clippy --locked --all-features --all-targets`, the unit and
narrow integration tests, `python3 -B tools/check.py`. The full suite runs on
GitHub.
