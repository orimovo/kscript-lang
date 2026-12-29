# Rights of first-party libraries from a signed list

Milestone: 0.22.1. Rule: [rights of the first-party libraries](../docs/packages.md#rights-of-the-first-party-libraries).

Done: the check of the signed list (`src/rights.rs`), its compiled ceiling, the
rights on the application's own line, `false`, the `listed` digest in the lock
with `rights-changed`, and `listedRights` in `tree --why`.

Checks: `rights::tests`, `modules::tests::the_signed_list_gives_rights_to_the_line_of_the_application`,
`modules::locks::the_listed_rights_have_one_text`.

Packaging: `tools/dist.py`, `tools/catalogue.py`, `tools/setup.rs`, the
installers and uninstallers carry the list in the developer profile when the
signed index names one. Production carries none: it has no host support, and
`tools/dist.py` fails if its command names the list. Checked with a stand-in
index on Linux. Windows and macOS are not checked, and `install.ps1` has no test
with a list.

The minimum catalogue tag is `catalog/1356.1`, which `catalogue.json` now pins.
Run against that release on Linux, with a build holding the publisher's key:
`lib add` of client, console, queue and routes asked for no right, `lib why`
showed the listed ones, `--locked` passed, `--service` was still needed,
`"service": false` was refused by name and a changed byte was `KS_LOCK_DRIFT`.

Not done: a message that names `kscript lib update` for a package of another version;
the reason in `lib add --allow` over `false`; tests of the editor, `build` and
`serve`; the size of the minimal build.
