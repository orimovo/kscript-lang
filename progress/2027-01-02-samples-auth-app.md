# C# samples: auth-app

`samples/auth-app` is converted on kscript/auth, routes, orm and views: accounts, sign-in and out, password reset, API tokens, the profile and the notes of guests and users. Rows C-76 to C-94, C-96 and C-97 in `tests/samples/gaps/c.json`. Passkeys are a gap.

The original's 7 cases are there. `tests/safety.test.kscript` adds cases for who may see and change what: another's note and token, forms without the session's proof, sign-out, the same answer for known and unknown addresses, extra form fields and the limit on tries.

`tests/forms.test.kscript` adds cases from the review: a refused sign-up, reset and profile form is the page again through `->refused`, signing in goes back to `/profile` when that asked for it, a wrong password for a token shows the account page, and a token shows its date.

The sample runner gives kscript/orm `"handlers": true` for this sample only, in its scratch copy.

Checked: the sample runner and `tools/check.py`, on Linux x64. Sign-up, sign-in, profile, a token made and revoked, sign-out and a reset request in Chromium, with `--env local`. After five wrong passwords the provider refuses the right one as it refuses a wrong one.

Not checked: a password reset with its mailed code, so nothing shows that old sessions and tokens end with it. Windows and macOS.
