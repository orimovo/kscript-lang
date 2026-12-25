# Accounts: a taken address, and links from other sites

Unreleased. Decided by the owner on 25 December. Security-relevant: it needs an independent review of `services/src/identity` and `kscript/auth` in kscript-libraries. The code is there, in `kscript/auth` 0.1.0-rc.21 and `kscript-services`. Release both together.

## Somebody signed up with my address and a passkey

| Address of an account with only passkeys | Before | Now |
| --- | --- | --- |
| Not confirmed | No mail opened it. Only the operator could help | A sign-in link or a reset opens it, removes every passkey, session, token and waiting code, and confirms the address |
| Confirmed | No mailed link opens it | The same |

- The page for a lost passkey mails the sign-in link when the address is not confirmed. `kscript make auth --passkeys` has a page for it at `/sign-in`.
- ⚠️ An honest person who never confirmed the address loses the passkeys with the first mailed link. The account page says so.
- The name and the facts that the stranger wrote stay, as they do for an account with a password.
- No answer says whether an address has an account.

## A link on another site opens my page

| Request with the session cookie, started by another site | Before | Now |
| --- | --- | --- |
| `GET`, `Sec-Fetch-Mode: navigate`, `Sec-Fetch-Dest: document`, signed in | 401 | The page |
| A script, image, frame, prefetch or `HEAD`, one of these headers missing, or a guest | 401 | 401 |
| Anything that writes | 401 | 401, also with the proof of a page |

- Session values can be read there and not written. A flashed value waits for the next page of the own site.
- `auth.visitor`, `Accounts.login`, a new session, and clearing a cookie still need the own site.
- `Sec-Fetch-User` is not asked for: a redirect in web mail opens a page without it.
- The provider notes the visit, so a link starts the idle time again.
- ⚠️ A `GET` handler that changes something can now be reached from another site. None of the examples, starters or packages has one: they were read, and `tests/signed_in.py` compares the provider's tables before and after.

| Checked | How |
| --- | --- |
| Provider | `cargo test --locked --manifest-path services/Cargo.toml passkeys`, and `session` |
| VM and built programs | `tests/signed_in.py`, `tests/passkeys.py`, `tests/make_auth.py`, `tests/accounts.py`, `tests/sessions.py` and `tests/browser_auth.py` of kscript-libraries |
| That the tests see a fault | 13 broken forms of the library and 13 of the provider, each red |
| Chromium: a link on another site opens the page of the signed-in person, a form there signs nobody out | `tests/accounts.py --browser`, by hand on macOS. Red with the library of before |
| Not checked | Safari and Firefox |
