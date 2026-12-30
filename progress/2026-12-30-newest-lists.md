# The signed lists of the newest release can be read and fetched

The part that `lib add`, `lib update` and `update` share (`src/newest.rs`). No command uses it yet. The developer installers and setup now install each list that the signed index names beside the catalogue.

| What | Rule |
| --- | --- |
| Accepted release | The highest signed index of the installed one and those kept in `registry/<run>.<attempt>`, not below the minimum. Read without any network |
| List | Its bytes have the digest that the index names, else it is an error |
| Fetch | A newer release is written aside with its lists and renamed once. An older or equal one changes nothing |
| Download | HTTPS, to the hosts of GitHub alone, three tries within one time limit, never more than the limit. No message of curl is shown |

```sh
cargo test --features host,ide newest::
python3 -B -m unittest discover -s tools -p test_catalogue.py
```

## Still to do

* The commands.
* `tools/starter_upgrade.py` does not yet show that a project keeps its listed rights over an update: its new build has no publisher key, so it reads no list. It has to before the next release.
* An installation whose index names a list that it lacks keeps it lacking until `kscript update` fetches it. Only a setup from before this change, given such a catalogue by hand, makes one.
* `newest::get` has its own request code, beside `releases.rs`, until the commands move to it.

## Not run

Nothing against GitHub. Windows and macOS. The installer smoke test with a signed release (CI).
