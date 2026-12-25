# Accounts: a taken address, and links from other sites

Unreleased. Decided by the owner on 25 December. Security-relevant: `services/src/identity` and `kscript/auth` in kscript-libraries have had [an independent review](#independent-review). The code is there, in `kscript/auth` 0.1.0-rc.21 and `kscript-services`. Release both together.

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

## Independent review

25 December, by a reader who wrote none of it. No way into another account and no write behind a link was found, so no program code changed. New tests cover what had none.

| Tried | Result | Test in kscript-libraries |
| --- | --- | --- |
| Capitals in the address, and similar addresses with a dot, a `+` or a longer domain | The link goes to the stored address and reaches that account only | `a_link_reaches_an_address_in_any_letter_case_and_no_similar_one` |
| A sign-in, a proof and a sign-up that the stranger began before the link | All refused after it | `what_a_stranger_began_before_the_link_ends_with_it` |
| A link that ended, was used, is for something else or went to another mailbox | Refused. Nothing changes. The end of a reset link had no test | `a_link_that_ended_or_was_replaced_changes_nothing` |
| Four links at once, and one link four times at once | One wins | `one_of_several_links_at_once_takes_the_account` |
| `Accounts.login` behind a link on another site | Refused. This had no test | `tests/accounts.test.kscript` |
| A guest's values and passkey options behind such a link, also with a fresh cookie | Nothing. This had no test | `tests/sessions.test.kscript` |
| One of the `Sec-Fetch` headers sent twice | 400 or 401 | `tests/signed_in.py` |
| A redirect over a third site, and a form that only asks, in Chromium | The page, signed in, without a cookie in the answer | `tests/accounts.py --browser`, by hand on macOS |

19 broken forms of the provider ran in one build. Three of them had no test: the end of a reset link, and the purpose and the address of a code. With `a_link_that_ended_or_was_replaced_changes_nothing` each of the 19 has a red test. 13 broken forms of `kscript/auth` from the build and ten new ones are red too.

⚠️ Left as they are, and in the README of `kscript/auth`:

- Somebody who keeps asking for mails, or a stranger who keeps signing out everywhere, can hold up the owner's link. Neither gets in by it. The same is true of every mailed link.
- Open web sockets, and rows that the program keeps by `subject`, outlive the link.
- An operator's `setAddress` makes an address unconfirmed, so a link mailed to the new one opens the account and removes its passkeys.
- A page on another site that moves on by itself counts like a click. It can only read as the person, on their own screen.
