# Review of accounts: signed-in user, session values, localhost and passkeys

Unreleased. An independent review of [the second round](2026-12-24-accounts-2.md). The libraries are on `feat/accounts-passkeys` of kscript-libraries.

| Found | Now |
| --- | --- |
| A stranger who always asked first for the way back of a lost passkey kept the owner out for ever. After a stop nobody could ask for two days | The browser that stopped it can ask at once. The wait, the mail and the stop link are the same |
| The documents said that a forwarded port counts as another computer. A tunnel without a proxy header counts as this one | [The rule](../docs/auth.md#sign-in-on-your-own-computer) says so |
| Nothing said that the lost passkey works on after the way back, and that a new password keeps the passkeys | In the chapter and in the README of `kscript/auth` |

| Checked | How |
| --- | --- |
| `let n: int? = session->value("k", null)` with a stored text, list and map is null | A program of my own, on the VM and built |
| 20 checks of the provider, each taken out alone: a test turns red for every one | `cargo test --locked --manifest-path services/Cargo.toml passkeys` on changed sources |
| 28 values at once, more than 32, more than 16 KiB, a flashed value read by 24 requests, values after signing out | A site of my own, on the VM and built |
| The repair | `a_stranger_who_asks_first_does_not_keep_the_owner_out`, and `tests/passkeys.py` through `kscript/auth`. Both are red without it |
| Chromium with its own test device | `tests/passkeys.py KSCRIPT SERVICE --browser` on macOS |
| Not checked | A real phone, a security key, Safari and Firefox |
