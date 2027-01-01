# The C# samples on native

Written by `python3 -B tools/samples.py inventory`. Do not edit or count by hand. Originals: `samples/` of [orimovo/kscript](https://github.com/orimovo/kscript) at `86248ad2`, run with C# 0.72.0. A converted sample has the same path under [examples](../examples/samples).

**Whoever writes a sample differently adds a row under [Differences](#differences), also when the output is the same.** The same thing in the native spelling of the language itself (decided 24 December) needs none; a library, a function or a way round that has to be used instead does.

| | Count |
| --- | ---: |
| Sample files | 579 |
| C# passes: tests run and pass, other files check | 372 |
| Mistakes kept on purpose, which C# refuses | 207 |
| Anything else that C# fails | 0 |
| Test files, and their tests that C# passes | 127, 1378 of 1378 |
| Same | 157 |
| Different on purpose | 1 |
| Gap | 124 |
| Not yet converted | 297 |

## Differences

| Id | Kind | What | Files |
| --- | --- | --- | ---: |
| B-1 | gap, gap, ruled by the design owner: check finds what follows from a known type | `check` accepts an operation that the type of a value does not have, and only the run stops: C# check reports it. Ruled a fault (design, part A: error from check) | 3 |
| B-2 | gap, gap, ruled by the design owner: check finds what follows from constants | `check` accepts an operation on constants that always fails. Ruled a fault (design, part B) | 2 |
| B-3 | gap, gap, ruled by the design owner: a warning for a written map; an error in a catch that names the error type | `check` says nothing of a key that a written map does not have. Ruled a fault (design, part C: warning) | 4 |
| B-4 | gap, fault, ruled by the design owner: fix now (language.md, Declared fields only) | `->set` of a field that a struct does not declare is accepted and the field is dropped without a word. Ruled a fault, fix now (design) | 6 |
| B-5 | gap, on purpose, ruled by the design owner: .name is a function value (language.md:129) and the parameters of main are the arguments of the command | `check` accepts `.name` with nothing to read it from, and `main` with two parameters, which only the run refuses | 5 |
| B-6 | gap, gap, ruled by the design owner: check warns when a catch names an error that nothing declares or throws | A retired error name is accepted in `catch` | 3 |
| B-7 | gap, on purpose, ruled by the design owner: native spellings (language.md:935, :1493, :2621); `total + 1` alone is still open | Spellings that C# refuses are part of native: `let`, `var`, a trailing comma, `string?` as a field type, `$name` and `{name}` as plain text in quotes, and arithmetic as a statement of its own | 15 |
| B-8 | gap, ruled by the design owner: a wrong @param name should warn; two types in a file, an unhandled throw and a deprecated comment are on purpose | Where C# warns, native says nothing, or warns of something else: unused parameters, unused imports, deprecated calls, a doc comment for a parameter there is not, two types in a file, unhandled throws, unknown or misspelt error types | 34 |
| B-9 | gap, ruled by the design owner: -2 ** 2 should warn (language.md:78); the rest is on purpose (native-types.md:58, language.md:1493, :28) | Where C# warns of a trap in the spelling, native says nothing: a duration in quotes, `//` read as division, single quotes with `$name`, needless double quotes, `flag: true`, `-2 ** 2`, and adding before `%` | 7 |
| B-10 | gap, on purpose, ruled by the design owner: language.md:2517; methods inside a type are R-6 | There is no `factory:`, `try each`, `value:` rule or method signature on a type, so these mistakes cannot be made. The files are refused for the spelling, which proves nothing | 19 |
| B-11 | gap, on purpose, ruled by the design owner: language.md:2517 | A value has no neighbours (`.ahead`, `.behind`): the files read a field the struct does not have | 3 |
| B-12 | gap, on purpose, ruled by the design owner: language.md:2517; render is a library matter | There are no `extend` blocks and no planned statements such as `render` | 6 |
| B-13 | gap, on purpose, ruled by the design owner: native-types.md:58, and text takes no minus | Native refuses, at check and at run, what C# only warned about or ran | 44 |
| B-14 | gap, fault, ruled by the design owner for syntax errors: the span belongs at the end of the unfinished line; other places not ruled | The same mistake is reported at another place: mostly at the end of the line or the start of the next one, at the `import` rather than its path, or at the declaration rather than the field | 59 |
| B-15 | gap, gap, ruled by the design owner: an unknown label names the nearest parameter and offers a fix | Native offers a fix for only a few mistakes, and its errors carry other or no replacement | 131 |
| B-20 | worked around, gap, ruled by the design owner: a list literal and a let of one get their item type; a var gets a message that says to write the type | A function with `self` called as a method refuses named arguments (`This method takes positional values`), so it is called as a function | 9 |
| B-21 | worked around | `common` has no `by:` and no `least`: the file declares a function with the same parameters | 9 |
| B-22 | worked around | There is no `.field` shorthand for the loop item or `this`: `row.idd`, `this.txt` | 2 |
| B-23 | worked around | Padding is `padStart` of kscript/collections | 3 |
| B-24 | worked around | There are no known folders (Downloads): `io.app` names the app's own folders | 1 |
| B-25 | worked around | A type does not extend another: it meets a contract where it is used | 3 |
| B-26 | worked around | A union of words or `Type.fields` is a declared `enum` | 2 |
| B-27 | worked around | An imported file may not run statements at its top level: the files of an import cycle declare `main` | 2 |
| B-28 | worked around | There is no `->each`: a `for` loop | 1 |
| B-29 | on purpose, language.md:498 | A private field belongs to the file that declares it (language.md, Private fields; security.md), where C# binds it to the methods of the type. The type is in a second file, which native refuses with KS_PRIVATE | 2 |
| B-16 | gap, gap, ruled by the design owner: a warning (language.md, A statement that is only a value) | A line that computes a value and drops it says nothing (`total + 1`) | 2 |
| B-17 | gap | `wait` takes no names, so a misspelt argument name of it cannot be made: `wait(duration: 2s)` is refused too, and the fix `duration` does not run | 1 |
| B-18 | gap | There is no `extra:` on a struct: every value of it is refused, so the file proves nothing about a wrong one | 1 |
| B-19 | gap | A function value has no `->call`, with any number of arguments, so the file proves nothing about their number | 1 |
| B-36 | gap | `pattern:` takes a written regex only, never a const, so a wrong const cannot be told from a right one | 1 |
| B-37 | worked around | Refused at the same place, but for the spelling of something native does not have (`variants:`, `.ahead`, a const as a `pattern:`): the file proves nothing about its mistake (as B-10, B-11, B-36) | 4 |
| S-1 | gap | A fenced text block keeps the indentation of its lines. C# takes off that of the closing fence, and refuses a line indented less | 14 |
| S-2 | gap | An imported interface cannot use set<T>, as a field or inside a method: KS_TYPE, unknown or private type | 13 |
| S-3 | gap, a gap in the message, agreed; it must never show a hidden value | A value that fails its type says only `Invalid value type`; C# lists each item and the type's message. Native has them in err.errors, and an `else` message cannot name the value | 2 |
| P-1 | on purpose, 15-115 | A speed limit of a test is counted in steps, about twice what the run takes now, not in milliseconds | 7 |
| P-2 | on purpose, 02-021 | Money prints as its literal, GBP12.50 and -GBP12.50 | 2 |
| R-1 | worked around, gap, ruled by the design owner: such a const should be visible (language.md:2185), and say why when it is not | A top-level const holding a list or a fenced block is `Unknown name` inside a fn | 1 |
| R-2 | worked around, on purpose, with a better message, ruled by the design owner: language.md:24 | A struct read from a map without a value type loses its operators: KS_OPERATOR at run time. `map<V>` keeps them | 1 |
| R-3 | worked around, no format on date is on purpose (native-types.md:176); that the calendar takes no date is a gap of kscript-libraries | kscript/calendar does not take a native date, and a date has no format of its own | 2 |
| L-1 | worked around, gap: the design owner accepts the short form (1 January) | A method cannot write a field of `this` or an item of it; it assigns `this = this->set(..)`. The C# samples write a field directly on 18 lines and an item of one on 8, in 10 files (counted by pattern) | 8 |
| R-4 | on purpose, parity 02-034, ruled by the design owner; a better message is to come | A duration has no `iso()`: ISO text is written "PT{d.seconds}S", the same length of time spelled another way | 2 |
| R-5 | worked around, on purpose, ruled by the design owner: language.md:518 | No `construct`: a function builds the value, and the field it computes is `private set` with no default, so no other file can skip it | 3 |
| R-6 | worked around, gap to close, ruled by the design owner | A checked text type has no methods of its own: they are functions with `self` | 2 |
| R-7 | worked around, on purpose: parity 03-034 | `xs[-1]` is written `xs->last()` | 1 |
| R-8 | worked around, gap to close, ruled by the design owner, who overturns parity 03-049 | A list has no `min` or `max`: `sortBy` and `first` or `last` | 6 |
| R-9 | worked around, gap to close, ruled by the design owner | Several sort keys are one stable `sortBy` each, not a list as the key | 2 |
| R-10 | worked around, helpers go to kscript/collections; `sum(.field)` and `as set` are on purpose and get better messages | No `scan`, `group_by`, `to_map`, `positions_of`, `reduce`, `flat_map`, `reject`, `all`, `sum(.field)` or `as set`: loops, `filter`, `map`, `unique` or kscript/collections | 11 |
| R-11 | worked around, on purpose: parity 02-095 | `operator +` and `*` are `plus` and `times` on a struct | 2 |
| R-12 | worked around, on purpose, ruled by the design owner: language.md:2556 | `cells(as: T)` is `convert(from: csv)` of kscript/convert with a typed `let` | 1 |
| R-13 | worked around, on purpose: parity 02-038 | No month literal `1mo`: `calendar.addMonths` | 1 |
| R-14 | worked around, on purpose: parity 02-017 | `~/` and `%%` are `->divFloor` and `->modFloor` | 3 |
| R-15 | worked around, on purpose: parity 02-014 | `->sqrt()` and `->round(places)` are `sqrt` and `round` of kscript/math | 2 |
| R-16 | worked around, on purpose: parity 02-091 | A factory choosing among subtypes is one checked type with a function for each question; a token's neighbour, C# `.behind`, is passed in | 6 |
| R-17 | worked around, on purpose: parity 03-034 | Native stops where C# gave null, past the end of a list or on a nullable result, so a bound check or `??` is written | 2 |

## Added files

Needed by a conversion, with no original:

- `samples/scripts/tests/mistakes/sad-path/types/private-access-account.kscript`: private-access.kscript imports the type from it: on native a private field belongs to the file that declares it, so only a second file can be refused (B-29)

## Every sample

| Original | Kind | C# passes | Converted | State |
| --- | --- | --- | --- | --- |
| `samples/auth-app/_components/account-details.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/api-tokens.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/forgot-password-form.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/passkey-list.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/profile-editor.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/reset-password-form.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/sign-in-form.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/sign-up-form.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/_components/status-message.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/controllers/accounts.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/controllers/notes.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/database/migrations/2026_11_22_185206_create_profiles.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/database/migrations/2026_11_27_174401_create_notes.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/database/migrations/2026_11_28_102922_ownable_relations.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/models/guest.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/models/note.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/models/profile.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/models/user.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/requests/sign-up.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/routes/api.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/routes/web.kscript` | file | yes | no | not yet converted |
| `samples/auth-app/tests/notes.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/auth-app/tests/pages.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/chat/controllers/chat.kscript` | file | yes | no | not yet converted |
| `samples/chat/controllers/echo.kscript` | file | yes | no | not yet converted |
| `samples/chat/middleware/invited.kscript` | file | yes | no | not yet converted |
| `samples/chat/routes.kscript` | file | yes | no | not yet converted |
| `samples/chat/tests/chat.test.kscript` | test | yes, 15 of 15 | no | not yet converted |
| `samples/chat/types/reaction.kscript` | file | yes | no | not yet converted |
| `samples/components/_components/recipe-card.kscript` | file | yes | no | not yet converted |
| `samples/components/book.kscript` | file | yes | no | not yet converted |
| `samples/components/desktop.kscript` | file | yes | no | not yet converted |
| `samples/components/lib/recipes.kscript` | file | yes | no | not yet converted |
| `samples/components/print.kscript` | file | yes | no | not yet converted |
| `samples/components/tests/recipe-card.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/data/database/migrations/2026_11_22_114149_create_shop.kscript` | file | yes | no | not yet converted |
| `samples/data/database/seeders/products.kscript` | file | yes | no | not yet converted |
| `samples/data/models/order.kscript` | file | yes | no | not yet converted |
| `samples/data/models/product.kscript` | file | yes | no | not yet converted |
| `samples/data/models/stocked.kscript` | file | yes | no | not yet converted |
| `samples/data/shop.kscript` | file | yes | no | not yet converted |
| `samples/data/tests/product.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/data/types/order-status.kscript` | file | yes | no | not yet converted |
| `samples/documents/invoice.kscript` | file | yes | no | not yet converted |
| `samples/documents/letter.kscript` | file | yes | no | not yet converted |
| `samples/documents/paper.kscript` | file | yes | no | not yet converted |
| `samples/documents/report.kscript` | file | yes | no | not yet converted |
| `samples/http-app/api.kscript` | file | yes | no | not yet converted |
| `samples/http-app/controllers/people.kscript` | file | yes | no | not yet converted |
| `samples/http-app/middleware/security.kscript` | file | yes | no | not yet converted |
| `samples/http-app/requests/new-person.kscript` | file | yes | no | not yet converted |
| `samples/http-app/requests/people-query.kscript` | file | yes | no | not yet converted |
| `samples/http-app/routes.kscript` | file | yes | no | not yet converted |
| `samples/http-app/types/person.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/components/stat.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/desktop.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/lib/life.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/life.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/tests/life.test.kscript` | test | yes, 26 of 26 | no | not yet converted |
| `samples/programs/calculator/evaluator.kscript` | file | yes | yes | same (R-10, R-14, R-15, R-8) |
| `samples/programs/calculator/main.kscript` | program | yes | yes | gap (L-1, R-15, S-3) |
| `samples/programs/calculator/parser.kscript` | file | yes | yes | same (L-1, R-16, R-17) |
| `samples/programs/calculator/types/node-kind.kscript` | file | yes | yes | same |
| `samples/programs/calculator/types/node.kscript` | file | yes | yes | same |
| `samples/programs/diff/distance.kscript` | file | yes | yes | same (R-8, R-9) |
| `samples/programs/diff/lines.kscript` | file | yes | yes | same (R-8) |
| `samples/programs/diff/main.kscript` | program | yes | yes | gap (R-10, S-1) |
| `samples/programs/diff/packing.kscript` | file | yes | yes | same (R-8) |
| `samples/programs/diff/types/change-kind.kscript` | file | yes | yes | same |
| `samples/programs/diff/types/change.kscript` | file | yes | yes | same |
| `samples/programs/diff/types/parcel.kscript` | file | yes | yes | same |
| `samples/programs/ledger/ledger.kscript` | file | yes | yes | same (R-10, R-2, R-8) |
| `samples/programs/ledger/main.kscript` | program | yes | yes | gap (P-2, R-1, R-10, R-12, R-13, R-3, R-4, R-7, R-8, S-1) |
| `samples/programs/ledger/types/category.kscript` | file | yes | yes | same |
| `samples/programs/ledger/types/payment.kscript` | file | yes | yes | same (R-3) |
| `samples/programs/ledger/types/summary.kscript` | file | yes | yes | same (R-11) |
| `samples/programs/library/desk.kscript` | file | yes | no | not yet converted |
| `samples/programs/library/main.kscript` | program | yes | no | not yet converted |
| `samples/programs/library/types/genre.kscript` | file | yes | no | not yet converted |
| `samples/programs/models/author.kscript` | file | yes | no | not yet converted |
| `samples/programs/models/book.kscript` | file | yes | no | not yet converted |
| `samples/programs/models/loan.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/cell.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/copy-cell.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/mark-token.kscript` | file | yes | no | not yet converted (R-16) |
| `samples/programs/natives/name-token.kscript` | file | yes | no | not yet converted (R-16) |
| `samples/programs/natives/number-cell.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/number-token.kscript` | file | yes | no | not yet converted (R-16) |
| `samples/programs/natives/operator-token.kscript` | file | yes | no | not yet converted (R-16) |
| `samples/programs/natives/range-cell.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/sum-cell.kscript` | file | yes | no | not yet converted |
| `samples/programs/natives/token.kscript` | file | yes | yes | same (R-16) |
| `samples/programs/pathfinder/main.kscript` | program | yes | yes | gap (L-1, S-1) |
| `samples/programs/pathfinder/search.kscript` | file | yes | yes | same (R-10, R-17) |
| `samples/programs/pathfinder/types/heap.kscript` | file | yes | yes | same (L-1, R-14) |
| `samples/programs/pathfinder/types/terrain.kscript` | file | yes | yes | same |
| `samples/programs/planner/main.kscript` | program | yes | yes | gap (L-1, R-10, S-1) |
| `samples/programs/planner/order.kscript` | file | yes | yes | same (R-10, R-9) |
| `samples/programs/planner/types/groups.kscript` | file | yes | yes | same (L-1) |
| `samples/programs/planner/types/step.kscript` | file | yes | yes | same (R-6) |
| `samples/programs/routes/main.kscript` | program | yes | no | not yet converted |
| `samples/programs/routes/network.kscript` | file | yes | no | not yet converted |
| `samples/programs/routes/rounds.kscript` | file | yes | no | not yet converted |
| `samples/programs/routes/types/drop.kscript` | file | yes | no | not yet converted |
| `samples/programs/routes/types/road.kscript` | file | yes | no | not yet converted |
| `samples/programs/routes/types/stop.kscript` | file | yes | no | not yet converted |
| `samples/programs/spreadsheet/main.kscript` | program | yes | no | not yet converted |
| `samples/programs/spreadsheet/sheet.kscript` | file | yes | no | not yet converted |
| `samples/programs/spreadsheet/types/address.kscript` | file | yes | no | not yet converted |
| `samples/programs/spreadsheet/types/tally.kscript` | file | yes | no | not yet converted |
| `samples/programs/sudoku/main.kscript` | program | yes | yes | gap (S-1, S-2) |
| `samples/programs/sudoku/reader.kscript` | file | yes | yes | gap (R-10, S-2) |
| `samples/programs/sudoku/solver.kscript` | file | yes | yes | gap (S-2) |
| `samples/programs/sudoku/types/board.kscript` | file | yes | yes | gap (R-10, R-14, S-2) |
| `samples/programs/sudoku/types/solution.kscript` | file | yes | yes | gap (S-2) |
| `samples/programs/tests/calculator.test.kscript` | test | yes, 3 of 3 | yes | gap (P-1, S-1, S-3) |
| `samples/programs/tests/diff.test.kscript` | test | yes, 4 of 4 | yes | gap (P-1, S-1) |
| `samples/programs/tests/ledger.test.kscript` | test | yes, 2 of 2 | yes | gap (P-1, P-2, R-4, S-1) |
| `samples/programs/tests/library.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/pathfinder.test.kscript` | test | yes, 3 of 3 | yes | gap (P-1, S-1) |
| `samples/programs/tests/planner.test.kscript` | test | yes, 3 of 3 | yes | gap (P-1, S-1) |
| `samples/programs/tests/routes.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/spreadsheet.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/sudoku.test.kscript` | test | yes, 2 of 2 | yes | gap (P-1, S-1, S-2) |
| `samples/programs/tests/warehouse.test.kscript` | test | yes, 4 of 4 | yes | gap (P-1, R-5, S-1, S-2) |
| `samples/programs/warehouse/main.kscript` | program | yes | yes | gap (L-1, R-10, R-5, S-1, S-2) |
| `samples/programs/warehouse/types/floor.kscript` | file | yes | yes | same (R-10, R-5) |
| `samples/programs/warehouse/types/heading.kscript` | file | yes | yes | same |
| `samples/programs/warehouse/types/move.kscript` | file | yes | yes | same (R-6) |
| `samples/programs/warehouse/types/point.kscript` | file | yes | yes | same (R-11) |
| `samples/programs/warehouse/types/robot.kscript` | file | yes | yes | gap (L-1, S-2) |
| `samples/queue-app/jobs/orders.kscript` | file | yes | no | not yet converted |
| `samples/queue-app/jobs/send-welcome.kscript` | file | yes | no | not yet converted |
| `samples/queue-app/signup.kscript` | file | yes | no | not yet converted |
| `samples/queue-app/tests/jobs.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/counter.kscript` | file | yes | no | not yet converted |
| `samples/scripts/errors.kscript` | file | yes | no | not yet converted |
| `samples/scripts/errors/order-not-found.kscript` | file | yes | no | not yet converted |
| `samples/scripts/errors/out-of-stock.kscript` | file | yes | no | not yet converted |
| `samples/scripts/imports.kscript` | file | yes | no | not yet converted |
| `samples/scripts/lib/awards.kscript` | file | yes | no | not yet converted |
| `samples/scripts/lib/bookmarks.kscript` | file | yes | no | not yet converted |
| `samples/scripts/lib/limits.kscript` | file | yes | no | not yet converted |
| `samples/scripts/lib/strings.kscript` | file | yes | no | not yet converted |
| `samples/scripts/move-files.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/any-reply.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/backspace-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/division-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/long-tile.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/microwave-button.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/multiplier-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/number-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/number-setting.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/replacement-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/reply.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/setting.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/short-reply.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/square-tile.kscript` | file | yes | no | not yet converted |
| `samples/scripts/natives/tile.kscript` | file | yes | no | not yet converted |
| `samples/scripts/oldest.kscript` | file | yes | no | not yet converted |
| `samples/scripts/repos.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/highlight.test.kscript` | test | yes, 10 of 10 | no | not yet converted |
| `samples/scripts/tests/language/block-functions.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/boolean-negation.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/builtin-api.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/calendar-helpers.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/call-binding.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/catch-propagation.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/checkout-workflow.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/language/collections.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/computed-keys.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/computed-values.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/control-flow.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/convert.test.kscript` | test | yes, 11 of 11 | no | not yet converted |
| `samples/scripts/tests/language/csv-values.test.kscript` | test | yes, 23 of 23 | no | not yet converted |
| `samples/scripts/tests/language/dates-and-durations.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/declaration-blocks.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/declaration-catches.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/dispatch-workflow.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/documented-constants.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/dynamic-dispatch.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/entry-function.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/entry/greet.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/entry/no-parameters.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/entry/renamed/start.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/entry/tools.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/entry/uses-tools.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/enum-words-and-fields.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/language/enums-and-flags.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/error-fields.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/errors-and-imports.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/errors/too-long.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/expression-operators.test.kscript` | test | yes, 11 of 11 | no | not yet converted |
| `samples/scripts/tests/language/extension-methods.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/extensions/calendar.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/fast-calls.test.kscript` | test | yes, 10 of 10 | no | not yet converted |
| `samples/scripts/tests/language/fast-loops.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/fast-numbers.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/fast-record-reads.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/file-paths.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/functions.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/graphs.test.kscript` | test | yes, 38 of 38 | no | not yet converted |
| `samples/scripts/tests/language/grid-cells.test.kscript` | test | yes, 16 of 16 | no | not yet converted |
| `samples/scripts/tests/language/grid-shapes.test.kscript` | test | yes, 13 of 13 | no | not yet converted |
| `samples/scripts/tests/language/guarded-errors.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/guards-and-inline-catch.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/imported-records.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/language/inventory-catch-filters.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/iteration-boundaries.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/joined-types.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/language/keyword-enum-values.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/lazy-sequences.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/license-issuer-guards.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/list-transformations.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/logging-levels.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/mail-routing.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/manifest-error-recovery.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/map-updates.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/masks.test.kscript` | test | yes, 40 of 40 | no | not yet converted |
| `samples/scripts/tests/language/methods-through-imports.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/language/money-arithmetic.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/money-conversion.test.kscript` | test | yes, 11 of 11 | no | not yet converted |
| `samples/scripts/tests/language/money-literals.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/money-settings.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/language/native-values.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/nested-strings.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/normalizers.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/one-line-fields.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/one-line-if.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/one-of-parameters.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/parsed-records.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/pattern-groups.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/pattern-literals.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/piped-callbacks.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/record-methods.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/records.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/recursion-and-scope.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/refined-string-values.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/regex-transformations.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/reservation-cleanup.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/retention-periods.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/review-scores.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/rule-constants.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/safe-calls.test.kscript` | test | yes, 4 of 4 | no | not yet converted |
| `samples/scripts/tests/language/safe-markdown.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/language/sets.test.kscript` | test | yes, 18 of 18 | no | not yet converted |
| `samples/scripts/tests/language/signing-keys.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/size-limits.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/string-blocks.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/test-checks-and-fakes.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/language/text-and-collection-helpers.test.kscript` | test | yes, 12 of 12 | no | not yet converted |
| `samples/scripts/tests/language/throw-values.test.kscript` | test | yes, 10 of 10 | no | not yet converted |
| `samples/scripts/tests/language/trailing-commas.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/type-factories.test.kscript` | test | yes, 23 of 23 | no | not yet converted |
| `samples/scripts/tests/language/type-neighbours.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/language/type-operators.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/language/typed-key-records.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/language/typed-loops.test.kscript` | test | yes, 14 of 14 | no | not yet converted |
| `samples/scripts/tests/language/types/account.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/big-multiplier.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/block.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/board.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/checker.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/directory.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/dispatch-policy.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/dispatch-team.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/dispatch-ticket.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/ell.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/fork.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/gap.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/instructions.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/key-batch.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/line-values.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/login-name.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/mirror.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/move.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/multiplier-entry.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/name-line.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/node-kind.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/node.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/office.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/part-number.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/person-name.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/plain-shape.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/point.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/prefixed-key.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/quiet-pair.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/review-score.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/road.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/rule.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/seat-allocation.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/shirt-size.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/shouted.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/staff.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/status-reader.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/step.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/stripe.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/team-address.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/timer-step.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/tree.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/triangle.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/types/work-order.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/language/value-copies.test.kscript` | test | yes, 31 of 31 | no | not yet converted |
| `samples/scripts/tests/language/variables-and-functions.test.kscript` | test | yes, 8 of 8 | no | not yet converted |
| `samples/scripts/tests/language/variables.test.kscript` | test | yes, 9 of 9 | no | not yet converted |
| `samples/scripts/tests/language/whole-numbers.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/mistakes/argument-kinds.test.kscript` | test | yes, 17 of 17 | no | not yet converted |
| `samples/scripts/tests/mistakes/convert.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/mistakes/csv-values.test.kscript` | test | yes, 12 of 12 | no | not yet converted |
| `samples/scripts/tests/mistakes/grid-shapes.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/scripts/tests/mistakes/sad-path.test.kscript` | test | yes, 472 of 472 | yes | gap (B-1, B-10, B-11, B-12, B-13, B-14, B-15, B-16, B-17, B-2, B-29, B-3, B-4, B-5, B-6, B-7, B-8, B-9) |
| `samples/scripts/tests/mistakes/sad-path/calls/arith-text.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/calls/assign-typed-var.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/bad-word-value.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15, B-24) |
| `samples/scripts/tests/mistakes/sad-path/calls/builtin-too-few.kscript` | file | refuses it, as meant | yes | gap (B-14, B-23) |
| `samples/scripts/tests/mistakes/sad-path/calls/builtin-too-many.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/call-variable-not-fn.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/calls/callback-number.kscript` | file | refuses it, as meant | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/calls/count-as-command.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/divide-by-zero.kscript` | file | refuses it, as meant | yes | gap (B-2) |
| `samples/scripts/tests/mistakes/sad-path/calls/email-invalid.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/empty-block-fn.kscript` | file | refuses it, as meant | yes | gap (B-15, B-20, B-21, B-8) |
| `samples/scripts/tests/mistakes/sad-path/calls/field-on-text.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/calls/field-typo-map.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/field-unknown-record.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/flag-map.kscript` | file | refuses it, as meant | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/calls/flag-on-non-bool.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/index-on-number.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/lambda-call-method-too-many.kscript` | file | refuses it, as meant | yes | gap (B-19) |
| `samples/scripts/tests/mistakes/sad-path/calls/lambda-too-many.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/calls/list-plus-number.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/calls/map-on-number.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/calls/method-on-number.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/calls/missing-return.kscript` | file | refuses it, as meant | yes | gap (B-13, B-14) |
| `samples/scripts/tests/mistakes/sad-path/calls/named-twice.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/null-field.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/null-method.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/calls/null-to-fn-param.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/one-of-both.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/one-of-neither.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/positional-and-named-same.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/range-rule.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/reassign-typed-var-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/reassign-typed-var.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/record-missing-field.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/record-unknown-named.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/record-wrong-field-type.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/repeat-text.kscript` | file | refuses it, as meant | yes | gap (B-1) |
| `samples/scripts/tests/mistakes/sad-path/calls/return-type-block.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/return-type-mismatch.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/set-unknown-field.kscript` | file | refuses it, as meant | yes | gap (B-4) |
| `samples/scripts/tests/mistakes/sad-path/calls/string-min.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/too-few-args.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/too-many-args.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/calls/unknown-command.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/unknown-method-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/unknown-method.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/unknown-named-arg-builtin.kscript` | file | refuses it, as meant | yes | same (B-23) |
| `samples/scripts/tests/mistakes/sad-path/calls/unknown-named-arg.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-arg.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-int.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/dot-members/in-loop-unknown.kscript` | file | refuses it, as meant | yes | same (B-22) |
| `samples/scripts/tests/mistakes/sad-path/dot-members/in-method-unknown.kscript` | file | refuses it, as meant | yes | same (B-22) |
| `samples/scripts/tests/mistakes/sad-path/dot-members/outside-type.kscript` | file | refuses it, as meant | yes | gap (B-5) |
| `samples/scripts/tests/mistakes/sad-path/dot-members/set-in-method-unknown.kscript` | file | refuses it, as meant | yes | gap (B-15, B-4) |
| `samples/scripts/tests/mistakes/sad-path/durations/bare-number.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/durations/date-minus-text.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/durations/date-plus-number.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/durations/quoted.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/durations/unknown-unit.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/elements/no-content.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/entry/main-called-at-top.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/entry/main-two-parameters.kscript` | file | refuses it, as meant | yes | gap (B-5) |
| `samples/scripts/tests/mistakes/sad-path/enums/arg-bad-text.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/assign-enum-var.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/compare-unknown.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/default-bad.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/dot-no-type.kscript` | file | refuses it, as meant | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/enums/dot-wrong-value.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/empty.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/field-default-type.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/match-unknown.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/enums/unknown-member.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/catch-without-try.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/err-field-typo.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/error-decl-dup-field.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/finally-alone.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/renamed.kscript` | file | refuses it, as meant | yes | gap (B-15, B-6) |
| `samples/scripts/tests/mistakes/sad-path/errors/throw-unknown.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/try-no-catch.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/errors/unhandled.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/errors/unknown-error-type.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-calls-itself.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-dot-value.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-gives-text.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-not-a-child.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-on-record.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/factory-two-parameters.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/signature-not-written.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/signature-without-factory.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/signature-wrong-return.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/try-each-empty.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/try-each-fallback-not-last.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/try-each-missing-pipe.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/factories/variants-retired.kscript` | file | refuses it, as meant | yes | same (B-37) |
| `samples/scripts/tests/mistakes/sad-path/flags/bool-param-number.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/flags/bool-param-text.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/flags/flag-twice.kscript` | file | refuses it, as meant | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/flags/flag-unknown-word.kscript` | file | refuses it, as meant | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/flags/not-on-non-flag.kscript` | file | refuses it, as meant | yes | gap (B-14, B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/flags/old-method-family.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-alias-missing-member.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-cycle-a.kscript` | file | refuses it, as meant | yes | gap (B-14, B-27) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-cycle-b.kscript` | file | refuses it, as meant | yes | gap (B-14, B-27) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-file-not-found.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-lib.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/imports/im-missing-import.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-twice.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-unknown-package.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/imports/im-unused.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/lists/string-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/assign-const.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/block-var-leaks.kscript` | file | refuses it, as meant | yes | same (B-28) |
| `samples/scripts/tests/mistakes/sad-path/names/const-plus-equals.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/deprecated.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/doc-param.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/duplicate-enum-value.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/duplicate-field.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/duplicate-fn.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/names/duplicate-param.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/duplicate-type.kscript` | file | refuses it, as meant | yes | gap (B-15, B-8) |
| `samples/scripts/tests/mistakes/sad-path/names/field-and-method.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/names/loop-var-after-loop.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/param-typo.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/pascal-type.kscript` | file | yes | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/names/plus-equals-undeclared.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/names/snake-case-fn.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/undefined-fn.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/undefined-var.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/used-before-declared.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/names/var-out-of-scope.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/neighbours/in-loop.kscript` | file | refuses it, as meant | yes | same (B-37) |
| `samples/scripts/tests/mistakes/sad-path/neighbours/made-alone.kscript` | file | refuses it, as meant | yes | gap (B-11) |
| `samples/scripts/tests/mistakes/sad-path/neighbours/other-type.kscript` | file | refuses it, as meant | yes | same (B-37) |
| `samples/scripts/tests/mistakes/sad-path/neighbours/outside-type.kscript` | file | refuses it, as meant | yes | gap (B-11) |
| `samples/scripts/tests/mistakes/sad-path/statements/break-with-body.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/statements/dropped-graph-result.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/statements/extend-non-fn.kscript` | file | refuses it, as meant | yes | gap (B-12, B-15, B-8) |
| `samples/scripts/tests/mistakes/sad-path/statements/extend-unknown-type.kscript` | file | refuses it, as meant | yes | gap (B-12, B-15) |
| `samples/scripts/tests/mistakes/sad-path/statements/planned-feature.kscript` | file | refuses it, as meant | yes | gap (B-12) |
| `samples/scripts/tests/mistakes/sad-path/statements/retired-command.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/statements/unknown-stmt-arg.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/ampamp.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/arrow-before-block.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/arrow-no-method.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/assign-in-if.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/assign-no-dollar.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/bare-word.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/break-outside-loop.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/call-double-comma.kscript` | file | refuses it, as meant | yes | same (B-23) |
| `samples/scripts/tests/mistakes/sad-path/syntax/catch-comma.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/comment-division.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/continue-outside-loop.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/double-comma.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/double-operator.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/elif-without-if.kscript` | file | refuses it, as meant | yes | gap (B-15, B-8) |
| `samples/scripts/tests/mistakes/sad-path/syntax/else-alone.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/elseif.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/empty-interp.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/extra-close-brace.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/flag-true.kscript` | file | yes | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/syntax/fn-no-body.kscript` | file | refuses it, as meant | yes | gap (B-15, B-8) |
| `samples/scripts/tests/mistakes/sad-path/syntax/fn-no-name.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/fn-printed.kscript` | file | yes | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/for-missing-in.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/for-missing-source.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/foreach.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/function-keyword.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/identifier-starting-digit.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/if-missing-arrow.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/if-no-cond.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/if-then.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/key-equals-arg.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15, B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/syntax/lambda-no-body.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/leading-comma.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/let.kscript` | file | refuses it, as meant | yes | gap (B-15, B-7) |
| `samples/scripts/tests/mistakes/sad-path/syntax/match-arm-no-arrow.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/match-no-arms.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/member-trailing-dot.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/method-no-parens.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/missing-colon-map.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/missing-comma-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/needless-double.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/number-two-dots.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/param-with-dollar.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/pipepipe.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/plusplus.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/power-negative.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/print.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/return-outside-fn.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/single-quote-var.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/switch.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/trailing-comma.kscript` | file | refuses it, as meant | yes | gap (B-15, B-7) |
| `samples/scripts/tests/mistakes/sad-path/syntax/trailing-operator.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/triple-equals-assign.kscript` | file | refuses it, as meant | yes | gap (B-14, B-15) |
| `samples/scripts/tests/mistakes/sad-path/syntax/two-statements.kscript` | file | refuses it, as meant | yes | gap (B-8) |
| `samples/scripts/tests/mistakes/sad-path/syntax/unbraced-interp.kscript` | file | refuses it, as meant | yes | gap (B-15, B-7) |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-block.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-comment.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-interp.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-list.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-map.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-paren.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-single.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-string.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/useless-expr.kscript` | file | refuses it, as meant | yes | gap (B-15, B-16) |
| `samples/scripts/tests/mistakes/sad-path/syntax/var.kscript` | file | refuses it, as meant | yes | gap (B-15, B-7) |
| `samples/scripts/tests/mistakes/sad-path/syntax/while-no-cond.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/syntax/wrap-mod.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/syntax/yes-no.kscript` | file | refuses it, as meant | yes | same (B-20, B-21) |
| `samples/scripts/tests/mistakes/sad-path/types/as-unknown-type.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/types/convert-unknown-format.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/dollar-type.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/extends-missing-method.kscript` | file | refuses it, as meant | yes | gap (B-15, B-25, B-8) |
| `samples/scripts/tests/mistakes/sad-path/types/extends-unknown.kscript` | file | refuses it, as meant | yes | gap (B-14, B-25) |
| `samples/scripts/tests/mistakes/sad-path/types/extends-wrong-sig.kscript` | file | refuses it, as meant | yes | gap (B-15, B-25, B-8) |
| `samples/scripts/tests/mistakes/sad-path/types/extra-error-option.kscript` | file | refuses it, as meant | yes | gap (B-18) |
| `samples/scripts/tests/mistakes/sad-path/types/field-type-lowercase-typo.kscript` | file | refuses it, as meant | yes | gap (B-13, B-15) |
| `samples/scripts/tests/mistakes/sad-path/types/fields-typo.kscript` | file | refuses it, as meant | yes | same (B-26) |
| `samples/scripts/tests/mistakes/sad-path/types/new-method.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/optional-on-type.kscript` | file | refuses it, as meant | yes | gap (B-15, B-7) |
| `samples/scripts/tests/mistakes/sad-path/types/private-access.kscript` | file | refuses it, as meant | yes | different on purpose (B-29) |
| `samples/scripts/tests/mistakes/sad-path/types/rule-const-not-pattern.kscript` | file | refuses it, as meant | yes | same (B-37) |
| `samples/scripts/tests/mistakes/sad-path/types/rule-const-unknown.kscript` | file | refuses it, as meant | yes | gap (B-36) |
| `samples/scripts/tests/mistakes/sad-path/types/rule-const-variable.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/rule-unknown.kscript` | file | refuses it, as meant | yes | gap (B-13) |
| `samples/scripts/tests/mistakes/sad-path/types/two-types-file.kscript` | file | yes | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/union-wrong.kscript` | file | refuses it, as meant | yes | same |
| `samples/scripts/tests/mistakes/sad-path/types/unknown-field-type.kscript` | file | refuses it, as meant | yes | gap (B-13, B-14) |
| `samples/scripts/tests/mistakes/sad-path/types/unknown-type-param.kscript` | file | refuses it, as meant | yes | gap (B-14) |
| `samples/scripts/tests/mistakes/sad-path/types/value-callback-two-params.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/value-on-record.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/value-pattern-still-checks.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/value-text-method.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/value-twice.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/value-typed-param-takes-text.kscript` | file | refuses it, as meant | yes | gap (B-10) |
| `samples/scripts/tests/mistakes/sad-path/types/word-union-typo.kscript` | file | refuses it, as meant | yes | same (B-26) |
| `samples/scripts/tests/mistakes/text-arguments.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/scripts/tests/mistakes/trailing-commas-wrapped.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/mistakes/trailing-commas.kscript` | file | refuses it, as meant | no | not yet converted |
| `samples/scripts/tests/performance/cache.test.kscript` | test | yes, 1 of 1 | no | not yet converted |
| `samples/scripts/tests/performance/errors/too-big.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/performance/graphs.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/performance/syntax.test.kscript` | test | yes, 16 of 16 | no | not yet converted |
| `samples/scripts/tests/performance/types/box.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/random-bytes.test.kscript` | test | yes, 1 of 1 | no | not yet converted |
| `samples/scripts/tests/run/setup-handle.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tests/scripts.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/scripts/tests/strings.test.kscript` | test | yes, 5 of 5 | no | not yet converted |
| `samples/scripts/tests/types.test.kscript` | test | yes, 2 of 2 | no | not yet converted |
| `samples/scripts/tour.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/bookmark.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/link.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/medal.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/owner.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/repo.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/visibility.kscript` | file | yes | no | not yet converted |
| `samples/search/catalogue.kscript` | file | yes | no | not yet converted |
| `samples/search/database/migrations/2026_12_10_011517_create_books.kscript` | file | yes | no | not yet converted |
| `samples/search/models/book.kscript` | file | yes | no | not yet converted |
| `samples/search/tests/book.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/storage/notes.kscript` | file | yes | no | not yet converted |
| `samples/task-board/_components/finished-count.kscript` | file | yes | no | not yet converted |
| `samples/task-board/_components/task-board.kscript` | file | yes | no | not yet converted |
| `samples/task-board/tests/board.test.kscript` | test | yes, 15 of 15 | no | not yet converted |
| `samples/types/accounts.kscript` | file | yes | no | not yet converted |
| `samples/types/dimensions.kscript` | file | yes | no | not yet converted |
