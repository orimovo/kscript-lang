# Rights of first-party libraries from a signed list

Milestone: 0.22.1. Rule: [rights of the first-party libraries](../docs/packages.md#rights-of-the-first-party-libraries).

Done: the check of the signed list (`src/rights.rs`), its compiled ceiling, the
rights on the application's own line, `false`, the `listed` digest in the lock
with `rights-changed`, and `listedRights` in `tree --why`.

Checks: `rights::tests`, `modules::tests::the_signed_list_gives_rights_to_the_line_of_the_application`,
`modules::locks::the_listed_rights_have_one_text`.

Not done: the production archive, installers, update, rollback and uninstall
carrying the three files; the release build checking them; the minimum catalogue
tag; a message that names `kscript lib update` for a package of another version;
the reason in `lib add --allow` over `false`; tests of the editor, `build` and
`serve`; the size of the minimal build.
