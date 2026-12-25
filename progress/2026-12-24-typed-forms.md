# Forms are read by their declared types

Closes 06-034 and 06-042 of the [old feature table](../plans/parity/http-web.md), and 09-028 with [forms that ask the database](#forms-that-ask-the-database). The rules are in [Read a form](../docs/language.md#read-a-form) and [A page for a refused form](../docs/language.md#a-page-for-a-refused-form).

| Before | Now |
| --- | --- |
| `->form(lists:, numbers:, flags:)` named every field again | The struct says it. One text fills a `list<T>`, and items become `int`, `float` or `bool` |
| Application code had no reading of its own | `T.fromForm(fields)`, on the VM and in built programs |
| A typed handler always answered JSON | `post("/books", store)->refused(bookPage)` shows the form again |
| `web.form` sent back whatever `keep` named | The failure lists what may be shown, without `hidden` and `private` fields |
| `expected` was `#0[]` for a list of a declared type | `list<Title>` |
| A blank optional email was a wrong email | Not sent |
| A component action took only `int` and text | Also `float`, `bool` and `list<T>` |

## Needs both repositories

| Order | What |
| --- | --- |
| 1 | kscript-libraries `feat/web-forms`, then kscript-lang `feat/model-records` |
| 2 | This branch. The pinned catalogue keeps working: a library without the `form` hook is read as before |
| 3 | kscript-libraries `feat/typed-forms`, which needs this compiler, then the catalogue tag |

## Behaviour changes

| Change | With |
| --- | --- |
| `{"pages":"412"}` for an `int` is 422. So is `{"tags":"a"}` for a list | A library that exports `form`, such as kscript/routes 0.6.0-rc.7 |
| `expected` says `list<int>` instead of `int[]`. With the catalogue of 0.16.0 the JSON reply has an empty `expected` for a list, because that kscript/web knows only `int[]` | Any program |
| A required form field left blank and refused is `KS_FIELD` | Form reading only |
| An unticked `bool` input of a component is `false`, and a missing list is `[]` | Component actions |

## Left out

| What | Why |
| --- | --- |
| Uploaded files | `feat/binary-data`. A value that is not text already goes to the type check untouched |
| `bind` on a checkbox, radio group or multiple select | The view compiler refuses them (07-022) |
| Nested names such as `address.city`, numbers written with a comma | Not part of the design |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --features host --test it typed_forms::` | 14 passed on macOS |
| `python3 -B tools/check.py` | Passed |
| [CI by hand](https://github.com/orimovo/kscript-lang/actions/runs/51616531767) at `4bd3ff8a`, Linux, Windows and macOS | 48 jobs passed. `site` was skipped because the catalogue did not change |
| Production CLI in that run, x64 musl | 2,742,592 bytes. main has 2,730,304 |
| [Library tests with this compiler](https://github.com/orimovo/kscript-libraries/actions/runs/51616536285) | Passed |

## Forms that ask the database

`ask email free in User.email` and `ask team exists in Team` are lines of a `struct`. [The rules](../docs/language.md#ask-a-model-about-a-field) and [the guard](../docs/security.md#forms-that-ask-the-database). It reverses "No database queries in validation" of the [plan](../plans/plan-language.md#cross-field-rules), which now says how.

| Before | Now |
| --- | --- |
| A form showed "taken" only after the save, alone | Beside every other problem, in one reply |
| A missing team was a constraint error or a lookup by hand | An `ask` line |
| Nothing limited a guest who tries emails | The route names a budget, or it does not compile |

| Part | Where |
| --- | --- |
| Reading the line, checking it against the model | `src/syntax/rules.rs`, `src/compiler/asks.rs` |
| Which fields passed, and the entries of a "no" | `planned` and `answered` in `src/form.rs`, for the VM and built programs |
| The order: policy, budget, one call for each line, the reply | `src/compiler/scoped/asks.rs` |
| Completion, definition, `describe` | `src/editor/asks.rs`, `src/lsp/analysis.rs` |
| The queries, the 429 and the words | `kscript/orm`, `kscript/routes` and `kscript/web`, branch `feat/typed-forms` |

| Decided while building | Why |
| --- | --- |
| An `ask` line in a struct inside the body, or in one struct of a union body, is `KS_TYPE` | Nobody would run it |
| The nearest budget counts, not every one | One call for a request |
| The record that is being edited must come from a literal path segment or a provider | A value of the query would let the client choose what `free` leaves out |
| The body is bound after the other parameters | That record has to be known first |
| The policy of the handler is asked before the questions and again by the function | A caller it refuses must not learn what is taken |

⚠️ Two new examples, in [HTTP](../docs/http.md#ask-the-database-about-a-form) and the [language chapter](../docs/language.md#ask-a-model-about-a-field), are `fragment` until the catalogue has these libraries. Both were compiled by hand against the library branch. Tag the HTTP one `service` when the catalogue moves. Two older fragments became checked `error` examples, so the ceiling of `tests/docs_drift.rs` stays at 43.

| Not built | Why |
| --- | --- |
| Asking outside a typed handler, two fields together, a scope such as "in this team", a live "is it free" address | Not part of the design |
| Inputs of a component action | They are single values, not a struct |

### Checks of this part

| Command | Result |
| --- | --- |
| `cargo test --locked --features host --test it asks::` | 15 passed on macOS, on the VM and in built programs |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `python3 -B tools/check.py` | Clean |
| [Library tests with this compiler](https://github.com/orimovo/kscript-libraries/actions/runs/51635500451), with SQLite and PostgreSQL | Passed |
| [CI by hand](https://github.com/orimovo/kscript-lang/actions/runs/51635496424) at `4bd9dade` | ❌ All tests passed on Linux, Windows and macOS. `performance (host)` failed, and `ci-ok` with it |

⚠️ This cannot merge yet. The production CLI has 2,902,432 bytes in the musl build of that run, inside the 3,000,000. The glibc build has 3,053,200, and main leaves only 3,416 free there. A later trim takes off 3,680 (measured with musl). Merge `perf/smaller-command` first: a trial of both branches had 2,596,040 bytes with musl and passed `asks::` and `typed_forms::`.

## Independent review

Part one, 24 December, by a reviewer who wrote none of it, on macOS. Both regressions run on the VM and as built programs.

| Found | Fixed with |
| --- | --- |
| `web.form(…, keep: […])` with `form->problem(…, checked)` sent back a `list<T>` whose items are `hidden`. `web.fill(record)` kept such a list too. `->refused(page)` never did | A failing case first in `tests/typed-input.test.kscript` of kscript-libraries |
| A block library with a function `form` of its own, such as `form(self, name: string)`, no longer compiled | `typed_forms::a_librarys_own_function_named_form_is_no_hook` |

| Checked | How | Result |
| --- | --- | --- |
| `hidden`, `private` and `private set` fields, in lists, nested, derived, composed and in unions | Run on the VM | In no reply, page, log or error |
| 1e3, +7, 007, -0, 0x10, NaN, inf, other scripts' digits, 5,000 digits, both ends of `int` | Run on the VM | Refused, or exact |
| JSON, typed literals and plain bindings with text for a number | Run on the VM | Refused |
| Lists of 9,001 items, 127 and 129 fields of one name | Run on the VM | Read or refused. At most 64 entries in `errors` |
| Guards, path types, methods, media types and unions, 27 requests | Run over HTTP on the VM and as a built program | The same answers. A refused caller never got the page |
| A policy on the handler or the page, a page that throws, a forged `showable` | Run over HTTP on the VM | The same |
| 25 input types with 27 values in a component action, against the compiler of main before this change | Run on the VM | Only `float`, `bool` and `list` differ |
| 82 example and test files of `catalog/476.1`, against the same compiler | Checked, and the tests run on the VM | No difference. 66 compile. The other 16 lack a package or file here and give the same error |
| The editor's answers, the debugger, Linux and Windows | CI only | |

### Independent review of the ask lines

Part two, 24 December, by a reviewer who wrote none of it. The HTTP rows ran on macOS with the real libraries, SQLite and a proxy that counts what reaches the database.

| Found | Severity | Fixed with |
| --- | --- | --- |
| A hidden value in a `string` field skipped its question and the handler ran. Only a library whose `form` or `input` hook hides values can cause it, and none does | Low | `KS_HIDDEN` for the field. `asks::a_hidden_value_is_refused_and_not_passed_over` |
| `/x/:n<int>` with a handler that does not read `n`: `/x/zz` was asked about, and answered "taken" or 404. If the budget reads `n` and nothing is asked, nobody checked it and the handler ran | Low | Segments are checked before the first question. `asks::a_path_that_does_not_fit_asks_nothing` |
| The example budget counts one address, so a guest with many has no limit: 120 addresses made 240 reads | Medium | The examples count everyone too, and the docs say why. `/news` in `tests/form_asks.py` |

| Tried | How | Result |
| --- | --- | --- |
| Quotes, `%`, `_`, wide letters, NUL and 400,000 characters as the value | HTTP, VM and built program | Bound as a parameter or never sent. PostgreSQL cannot hold NUL, so there the answer is 500, as for the save |
| 60 requests at once from one address | The same | 20 were asked, 40 got 429 or only the cheap problems |
| 60 taken against 60 free emails | The same | Medians of 3.96 and 3.95 ms in a built program, 5.12 and 4.90 on the VM. The same reads |
| A read that takes 7 s | The same | 500 after 5.5 s, nothing saved. The next request works |
| 20 malformed or misplaced requests: another method, a query for a body, no media type, a name twice, 3,000 fields, someone else's record, `?user=1` | The same | No read before a guard, a path or a cheap rule. A twice named field is a problem of that field |
| Asking structs that are composed, in another file, with private fields, generic, nested, recursive, in lists and in unions | VM with a stand-in library | Asked, or refused at build |
| Budgets that throw, answer `any` or null, or take the body | The same | Never a pass |
| Permissions of the library, the query text, `except` from a wildcard | Read only | |
| PostgreSQL, Linux, Windows | CI only | |
