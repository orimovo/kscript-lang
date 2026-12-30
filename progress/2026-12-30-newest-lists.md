# The signed lists of the newest release can be read and fetched

The part that `lib add`, `lib update` and `update` share (`src/newest.rs`). No command uses it yet.

| What | Rule |
| --- | --- |
| Accepted release | The highest signed index of the installed one and those kept in `registry/<run>.<attempt>`, not below the minimum. Read without any network |
| List | Its bytes have the digest that the index names, else it is an error |
| Fetch | A newer release is written aside with its lists and renamed once. An older or equal one changes nothing |
| Download | HTTPS, to the hosts of GitHub alone, three tries within one time limit, never more than the limit. No message of curl is shown |

```sh
cargo test --features host,ide newest::
```

## Still to do

* The commands, and setup copying the lists beside the installed catalogue. Setup has to ship with the first release that reads them.
* `newest::get` has its own request code, beside `releases.rs`, until the commands move to it.

## Not run

Nothing against GitHub. Windows and macOS.
