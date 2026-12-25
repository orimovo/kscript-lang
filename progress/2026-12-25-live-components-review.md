# Review of the first half of the live components

An independent security review of [components that keep their own state](2026-12-24-live-state.md), by attacks on a running site. Branch `feat/live-state` in kscript-lang and kscript-libraries.

## Found and repaired

| What happened | Now | Test |
| --- | --- | --- |
| `Row(id: 1)` with a button "Erase". Another person adds a row above, and the press erased the new row | The value that an action reads of what the page passed in is signed. Another one there is 409 | `live.py` `records`, `the_library_gets_what_the_page_passed_in_and_an_action_reads`, `a_press_on_a_model_is_bound_to_its_id` |
| A state of `/doc?id=1` worked on `/doc?id=2` | The same rule | `live.py` `records` |
| After an action removed the first row, the next one took over its state | The state is dropped when the ID there changed | `live.py` `records`, `/moved` |
| Any package without rights could sign a state for a component of the application | `KS_GRANT`, also through a named import or a function value | `another_package_draws_components_but_does_not_steer_them` |
| A password input outside a form was readable in the source of the page | `KS_VIEW` | `what_is_typed_in_secret_is_not_written_back` |
| What was typed into an input of a `hidden` type came back in the page after a refusal | It does not | The same |
| `list<Pin>` of a hidden type, and a struct with a `private set` field, were accepted. Each later press was 500 | `KS_HIDDEN`, `KS_PRIVATE` | `what_a_visitor_may_not_see_never_travels` |
| With a shared key and a new version of the site, each press on an open page was 500, for 12 hours | 409 with a page that works | `live.py` `renewed` |
| The first press of a visitor was refused when that page had set the session cookie | It works, only from a page of this site | `live.py` `seals` |
| `sid`, `auth_token`, `PHPSESSID` and guest cookies did not bind a page to a person | They do | `live.py` `seals` |
| A `hidden` value that an action reads was not part of that | It is, in the signature only | `the_library_gets_what_the_page_passed_in_and_an_action_reads` |
| Two components of one name and shape in two files, or one on two sites with one key, took each other's state | The file and the host are signed | `another_package_…`, `live.py` `seals` |
| A file or a repeated text for a text input, and thousands of fields, were 500 | 403 and 400 | `live.py` `posted` |
| Text over 16 KiB was 500 after the action had run | 422 beside the input, before it runs | `live.py` `posted` |
| A plain visit with the header of the script got a part of the page | The whole page | `live.py` `posted` |

Each repair was broken on purpose, and its test failed.

## Tried, and held

| Attack | Answer |
| --- | --- |
| A changed, cut, old, deeply nested or foreign seal, and one of another component, page, person or site | 409 |
| A press or a choice that the page does not offer, or that is disabled | 403 |
| A press without the guard's permission | The guard refuses. It runs once, the page function twice |
| A package that brings its own `kscript/component` | Does not build |
| A post from another site, `PUT`, `//evil.test/`, line ends in the path | 403, 405, 400 |
| `</script>`, `onfocus=`, `<img onerror>` typed into a form, a live input, the address and a link | Text only, in Chromium |
| A key of 5 and of 31 bytes | The start stops. The message holds neither the key nor its length |

## Left

| What | Why |
| --- | --- |
| One text of a plain form over 8,192 bytes as sent is 400, and the script says that the site was not reached | The limit of all forms. In the guide |
| An action that returns over 16 KiB is 500 after it ran | Only its author can know the size before. The message names the field. In the guide |
| A list of records that cannot travel and have no field `id` is not signed | Give them one |
| A session cookie of another name does not bind a page | In the guide. The compiler could learn the name later |

## Policy of the page

`component.policy` adds `script-src 'self'` and `connect-src 'self'` to the strict one. So a page may run every script file of the same site and ask every address of it. Inline script, `eval`, other sites, styles, images and frames stay closed.

`kscript/routes` could send it by itself. It already does so only for a page that drew a component, and `/none` in the same site kept the strict policy. `kscript/http` would have to accept exactly this text without an entry in `kscript.json`. ⚠️ On a site that also serves files of its visitors as scripts, it is wider than the strict one. Built since, and that way is closed: [the policy of a live page](2026-12-25-live-page-policy.md).

## Checks

On macOS, with main (348) merged in.

| Command | Result |
| --- | --- |
| `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- docs_drift component live_ typed_forms view_ asks codes library_bundles` | Passes, with the released catalogue |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `cargo fmt --all --check`, `python3 -B tools/check.py` | Clean |
| In kscript-libraries: `tests/live.py CLI --browser` with Chromium, `tests/issues_web.py`, `tests/webstack.py`, `tests/readme_examples.py`, `tests/delivery.py` | Pass |
| Firefox and WebKit | Only on GitHub. [Run 51692117810](https://github.com/orimovo/kscript-libraries/actions/runs/51692117810) passed in all three before these repairs |
| A component that holds a real `kscript/orm` model | Not run. The test uses a small model library |
