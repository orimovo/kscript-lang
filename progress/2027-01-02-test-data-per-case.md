# Each test has data of its own

Release note: with `--service local` or `--temp-data`, each case of `kscript test` now starts with empty data. A project whose cases build on each other says `"test": {"data": "file"}` in `kscript.json`.

The cases of a file shared its data, and a case's server is stopped without warning. A shared-store lock it then held stayed taken, so a later case could find a room or key busy. Without data of its own, that is with a named `--service` and no `--temp-data`, nothing is started again between cases.

## Times

The sample runner on Linux x64, 4 cores, debug build, 228 s with data per file against 241 s per case, run back to back; another per-case run took 249 s. All samples passed unchanged.

## Checked

`test_grants`, `test_app`, `test_runner` and `local_service` of the Rust tests. `test_grants::each_case_has_data_of_its_own_unless_the_project_shares_it_in_a_file` fails without the change.

## Known limit

The runner does not release the locks of a server it stopped. A lock row of the store has a key, a token and an expiry, and no holder, so the runner has no way of the store's own to know which to free. Under `"data": "file"` such a lock still lasts until its lease ends, as `docs/testing.md` says. Left so: the default no longer shares a store between cases, and a holder for each lease is more than this is worth.

Not checked: Windows, macOS.

## A note on a missing table

A case that counted on an earlier one's migration now fails like a missing migration. Where such a failure comes with fresh data, on a case that is not the first of its file, its help says that each case starts with empty data and how to share it. No other failure is changed: a row that an earlier case made cannot be told from any other wrong expectation. `test --help` names `"data": "file"` too.
