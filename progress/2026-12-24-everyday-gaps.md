# Everyday gaps

Closes 01-048, 14-121, 14-124, 06-051, 03-018 and 17-004 and most of 01-128, 01-052 and 06-052 of the [old feature table](../plans/parity/README.md), and gives lists and maps an empty default.

| Before | Now |
| --- | --- |
| A JSON mapping renamed one field at one level | `"owner.login"`, `"items[0].price"`, nested mappings and lists of them, for reading and writing |
| A route read its body only under the names of the struct | `post("/repos", store)->reads(RepoApi)`. A wrong body is 422 under the names that were sent |
| An own error in a handler was 500 | `error SeatTaken(status: 409, exposed) { seat: string }`. Also `BadRequest`, `Unauthorized`, `Conflict`, `TooManyRequests` and `Unavailable`, with `retryAfter` |
| An error thrown in a guard closed the connection without an answer | Answered like one of the handler |
| An uncaught `Validation`, or JSON read through a mapping, showed no problems | Each problem with its path, never a value: [Uncaught errors](../docs/errors.md#uncaught-errors) |
| No capitals per word | `text->title()` |
| `todos: list<string> = []` was refused | Allowed for fields of a struct or component, and for parameters |
| `throw NotFuond` passed the check and answered 500 | A warning, `KS_ERROR_NAME` |

## Needs both repositories

| Order | What |
| --- | --- |
| 1 | This branch, after `feat/typed-forms` |
| 2 | kscript-libraries `feat/everyday-gaps`: kscript/http, kscript/web, kscript/routes. The digest of kscript/http in `src/modules.rs` is of that branch |

## Behaviour changes

| Change | With |
| --- | --- |
| A dot or bracket in the name of a JSON mapping is a path | Mappings of a flat key such as `"a.b"` |
| A thrown `Conflict`, `Unauthorized` and the others above answer their own status, not 500 | The new kscript/routes |
| A missing table or busy database (`Unavailable`) is 503, not 500 | The new kscript/routes |
| A plain-text or JSON answer over 500 hides its message unless the error is `exposed` | The new kscript/http |
| The error JSON of a failed run may have `problems` and `problemsLeftOut` | Any program |
| A throw inside `parallel` could stop the VM with an overflow | Fixed in `src/vm.rs` |

## Decided while building

| Rule | Why |
| --- | --- |
| `title()`: an apostrophe before a letter stays in the word also after a digit | `1960's` would become `1960'S` |
| Problems leave out the type of a `private` field | It is as private as the field |
| Model columns refuse `[]` and `{}` with `KS_CONST` | The database holds the default |

## Left out

| What | Why |
| --- | --- |
| Message templates, `abort()`, error pages, headers of an error, a log line of the message | Not part of the design |
| `->reads` for a list, a union or a result | Later |
| A type made from a sample file (01-128) | Not part of the design |
| JSON for 403, 404, 405 and 500 on API routes (06-052) | They stay plain text. An `exposed` error is JSON |
| The problems of an uncaught `parseJson()` without a mapping (01-052) | Only the code is shown. [Errors](../docs/errors.md#uncaught-errors) has the line that lists them |
| What the server log may say about a failed request | A question for the owner. It says only the code |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --all-features --test it`, the filters `mapping error_ status answers defaults title uncaught lsp:: typed_forms asks agents:: explain describe` | 255 passed on macOS. `profiles::installed_tools_use_project_selection_before_user_defaults` failed: this Mac has no installed catalogue |
| `cargo test --locked --all-features --bin kscript` | 421 passed. `memory::tests::a_run_is_charged_for_what_it_holds_and_nothing_beside_it` fails on this Mac without these changes too |
| `cargo clippy --locked --all-targets --all-features -- -D warnings` | Passed |
| `python3 -B tools/check.py` | Passed |
| kscript-libraries `tests/error_answers.py`, on the VM and as a built program with real requests | Passed |
| Production CLI, macOS arm64 | 2,411,216 to 2,444,368 bytes, the same after the review |

## Independent review

Every row has a regression that fails without its fix.

| Found | Now | Test |
| --- | --- | --- |
| A failure caught outside `parallel` gave its problems to a later, unrelated failure on the VM | Forgotten when it is caught | `uncaught_problems` |
| A null in a `hidden` field reached the visitor of an `exposed` error, with the field's name | The runtime removes every `hidden` field before the library sees the error | `error_status`, kscript-libraries `tests/error_answers.py` |
| A key that a `strict` mapping refuses was told as a missing field, with the name of the struct | `expected` is empty, and kscript/web has its own sentence | `json_mapping`, `uncaught_problems`, `tests/error_answers.py` |
| `any = []` was refused, though `any = 1` was not | Allowed | `empty_defaults` |
| `retryAfter` with a duration below zero sent `Retry-After: 0` | Left out | `tests/error_answers.py` |
| The checked examples of `docs/http.md` failed with the released libraries, in CI only | One needs the new kscript/routes and is a `fragment` until the catalogue is raised, and an older fragment is checked now. One lacked its `service` mark | `docs_drift` |

Left, and older than this work: `f() catch Taken => 1` is `KS_DUPLICATE` when `Taken` was imported by name. `try { } catch Taken { }` works.

## Partly done

These four rows stay open.

| Row | Missing | Who finishes it |
| --- | --- | --- |
| 06-052 | 403, 404, 405 and 500 as JSON on API routes | Everyday gaps, second round |
| 01-052 | A plain typed `parseJson()` that fails shows only its code | Everyday gaps, second round |
| 01-043 | Message text, default values and a parent for an error type | Everyday gaps, second round |
| 01-128 | A type made from a sample file | Starters and make |

## After binary data merged

The branch had replaced the reviewed fingerprint of kscript/http 0.3.0-rc.5 with that of its own edit, so the compiler refused the library that kscript-libraries main holds. Both are accepted now. The edit is 0.3.0-rc.6, and routes, web and orm have new versions too.
