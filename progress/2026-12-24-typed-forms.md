# Forms are read by their declared types

Closes 06-034 and 06-042 of the [old feature table](../plans/parity/http-web.md). The rules are in [Read a form](../docs/language.md#read-a-form) and [A page for a refused form](../docs/language.md#a-page-for-a-refused-form).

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
| Rules that ask the database (09-028) | A second change. Its codes `free`, `exists` and `limit` have room in `errors` |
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

## Independent review

24 December, by a reviewer who wrote none of it, on macOS. Both regressions run on the VM and as built programs.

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
