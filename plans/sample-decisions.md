# Differences from the C# samples that are on purpose

The design owner ruled each of these on purpose on 1 and 2 January 2027. A row of [the gap files](../tests/samples/gaps/a.json) that had no deciding line of its own cites its line here. A starred line stays only because it is hard to do, and is a limit rather than a design. A row may come back if people trip on it in numbers, starred ones first.

## The language samples

| Row | What native does otherwise |
| --- | --- |
| A-17 | Errors of a library have their own type and message: GraphError and MaskError where C# has Argument, Type or Format, and other words |
| A-19 | There is no csv value type: a block and typed text are text, so ->type() is not csv |
| A-20 | Reading a column no row reaches is not an error: there is no csv column read |
| A-21 | A test has no temporary file or folder and writes nothing without --write: KS_GRANT |
| A-22 | A test cannot fake HTTP without a "service" delegation for kscript/client in kscript.json: the whole file is KS_GRANT |
| A-23 | A test gives a setting another value for a case, not a variable of the system: a settings field and `settings.override` |
| A-24 | i18n.longDuration writes "1 hour, 30 minutes"; C# format_duration writes "1 hour 30 minutes" |
| A-25 | Text given for an enum must match the member exactly; C# ignores case |
| A-26 | A missing exchange rate is kscript/money's NoRate; C# adding the money fails as Type |
| A-27 | A caught error has no status to read: KS_FIELD when typed, KS_KEY when not |
| A-28 | err->where().calls has no frame for the callback and gives maps; C# err.calls lists each call as text |
| A-29 | A built-in error type is no value: its fields cannot be listed |
| A-30 | No kscript.json setting names another entry function; the C# app.main_function is not read |
| A-41 | Money is a 64-bit count of minor units: an amount of 1e28 is KS_OVERFLOW |
| A-43 | A checked text keeps no text as it was given: nothing like .group(.., raw) |
| A-44 | kscript/markdown leaves a javascript: link as its source text. C# writes a link to #. On purpose by the design owner; agreed by the security reviewer |
| A-45 | Text such as PT1H30M is not a duration |
| A-48 | parseJson refuses a whole number past int (KS_TYPE), so JSON cannot carry a big number in |
| A-49 | A number too big to keep is MathError (or KS_OVERFLOW for an int), not Limit |
| A-51 | No type factory and no `try each`, so no error that names every type or function tried |
| A-52 | Hashes and constant-time comparison are kscript/crypto with other names, and `sameSecret` takes the longer text as the hidden one |
| A-53 | kscript/crypto has no JSON web signature: the tests put one together in a struct of their own, which refuses nothing. The header and payload checks test that struct |
| A-54 | A fake model of kscript/ai that has no answer left throws `ai.AiError` without the prompt in its message; C# threw `AI` with it |
| A-60 | A trailing comma before a closing bracket on the same line is accepted |
| A-62 | Text is never converted to a number: toInt(), or fromForm for a record |
| A-63 | A float never becomes an int by itself: ->divFloor |
| A-65 | An exported struct without methods or defaults has no constructor in another file (KS_PRIVATE): a map checked by the result type |
| A-67 | `throw if condition` alone does not rethrow: `if condition => throw` |
| A-68 | No capture(into:): test.output of kscript/test |
| A-71 | A date and time needs an offset: Z is written; C# reads local time |
| A-72 | A list literal argument gives its bare words no enum |
| A-73 | A range value takes no step, and a loop step is a whole number: map or a loop |
| A-75 | No ->each, and a callback cannot write a captured var: a loop |
| A-79 | The path of a failed field is owner.id, without $. |
| A-80 | A checked type has no value: its values read as: a function works it out |
| A-82 \* | A map literal takes no computed or interpolated key: ->set |
| A-85 | No positional argument after a named one |
| A-86 | A function value takes positional arguments only: KS_LABEL |
| A-87 | No only(type), only(releases) or latest() on a list: loops and ->compare |
| A-90 | No cache groups, set_if_absent or clear_group: kscript/cache with tags |
| A-91 | == between types that are never equal does not compile (1 and "1"); C# !== answers true |
| A-92 | No ->from(type:) or ->to(type:): convert and toJson |
| A-93 | No cells(row:, column:, columns, not header, as:): convert(from: csv) with named number columns, kscript/csv decode and code; numbers stay text unless named |
| A-95 | No date_format type whose parse throws Format: calendar.parseDateAs answers null |
| A-100 | A flag cannot stand before the positional argument it follows in the signature |
| A-101 | An error is no value before it is thrown |
| A-102 | No err.line or err.calls: err->where() |
| A-103 | err.cause on a failure without one is KS_KEY; C# gives null: err->get("cause", null) |
| A-104 | A declared error's message cannot name its fields (KS_CONST): the one who throws writes it |
| A-106 | Comparisons do not chain: and |
| A-108 | No **= |
| A-111 | No is_even: ->modFloor(2) |
| A-114 \* | `catch T as name => value` does not parse: `err` |
| A-115 | No loop.index or loop.last: a loop over 0..length |
| A-116 | A for loop has no else: ask for the length first |
| A-119 \* | A member named `for`, `catch` or `not` cannot be a bare word: `K.for` |
| A-121 | A type cannot be made on email(domains: ..): a pattern |
| A-122 | A graph block writes named values as `: distance 57, lit`, not in brackets |
| A-123 | No `+`, `-`, `+=`, `-=` on a graph, no chain on its own line, no positions on add: extend, without, layout with pins |
| A-124 | middle gives a list of the nodes that tie |
| A-125 | A drawing is not a type (`extends Mask`, a top-level graph block): a function gives the text or mask |
| A-129 | A set has no + - += -=: ->union, ->add and ->difference |
| A-131 | A mask is no type: a function returns mask.define or mask.run. The built-in shape square is mask.square(2) under its own name, and of: fn is a changed grid |
| A-132 | A struct cannot be read from text by a pattern with named groups: a function finds and converts them |
| A-133 | A record has no computed field: a method |
| A-137 | A bare word is no literal of a checked text type: it is quoted |
| A-138 \* | A function cannot be named break: breakCount |
| A-139 | No ->pad on text: padEnd of kscript/collections |
| A-143 | No `\` line continuation in a string: join with + |
| A-145 | A parameter, loop variable or callback parameter cannot be changed (KS_IMMUTABLE): copy it to a var |
| A-146 | A method that changes `this` cannot be called on a new value such as `B()->bump()` |
| A-147 | A struct has no unary minus: a method `negated` |
| A-159 | `==` on a struct with a hidden field stops with KS_HIDDEN |
| A-160 | `crypto.jwk` gives its keys as crv, kty, x, y; C# as kty, crv, x, y |
| A-161 | kscript/crypto throws CryptoService where C# threw Type or Argument |

## The refused samples and the single scripts

| Row | What native does otherwise |
| --- | --- |
| B-18 | There is no `extra:` on a struct: every value of it is refused, so the file proves nothing about a wrong one |
| B-19 | A function value has no `->call`, with any number of arguments, so the file proves nothing about their number |
| B-21 | `common` has no `by:` and no `least`: the file declares a function with the same parameters |
| B-22 | There is no `.field` shorthand for the loop item or `this`: `row.idd`, `this.txt` |
| B-23 | Padding is `padStart` of kscript/collections |
| B-24 | There are no known folders (Downloads): `io.app` names the app's own folders |
| B-25 | A type does not extend another: it meets a contract where it is used |
| B-26 | A union of words or `Type.fields` is a declared `enum` |
| B-27 | An imported file may not run statements at its top level: the files of an import cycle declare `main` |
| B-28 | There is no `->each`: a `for` loop |
| B-31 | There is no `\|>` pipe: the function is called |
| B-32 | A file is imported once, not also a second time for one of its names: `KS_DUPLICATE_IMPORT` |
| B-33 | There is no `expect_error(contains:)`: `try`, `catch` and asserts on the error |
| B-35 | A field with a default is required in data from outside, so one problem more is reported than on C# |
| B-37 | Refused at the same place, but for the spelling of something native does not have (`variants:`, `.ahead`, a const as a `pattern:`): the file proves nothing about its mistake (as B-10, B-11, B-36) |
| B-41 | No `**=` and no `??=` |
| B-42 | Comparisons do not chain |
| B-43 | A range with a step is written only in a `for` loop, not as a value |
| B-44 | Values of two types cannot be compared, also by `===`: one is typed `any` |
| B-45 | `/=` of a whole number gives a float that it cannot hold: `divFloor` |
| B-46 | `?.` of a key that a map does not have stops with KS_KEY: `->get` |
| B-47 | There is no `try each`: a function and `catch` |
| B-48 | A number is `int` or `float`, not `number` |
| B-49 | There is no `->!` negation and no `guard`: `not` and `if not` |
| B-50 | `test.within` has no limit on the bytes allocated a run (`budget(allocates:)`); its `memory:` bounds what is held, so no limit on allocation is checked |
| B-52 | `echo` of a list prints it in brackets, where C# prints its items with commas: `->join(', ')` |
| B-53 | There is no `as` cast: `->toInt()` |
| B-54 | `->highlight()` is `md.highlight(code, language)` of kscript/markdown, which gives a whole `<pre><code>` block |
| B-57 | A service image must be pinned by SHA-256: `redis:7` is refused |
| B-58 | A setup is a value: another variable that holds it does not see a change |
| B-59 | A provider takes the setup and gives it back; `Setup` has no `root:` |
| B-60 | A mistake that native refuses when it checks cannot stand in a test file: each is a script of its own, which the test asks about with `test.cli` or `test.run`; there is no `expect_error` |
| B-62 | Text that reads as true or false, or as a number, is not converted where a parameter asks for a bool or a number |
| B-66 | There is no `csv` type and no `->cells()`, `->rows()` or `->column()`: the scripts keep that spelling and are refused for it, which proves nothing |
| B-40 | A store of kscript/cache holds at most 256 entries (C#: 10,000) and texts only, takes the time and the life of each, and has no lazy `remember` |

## The data, queue, storage and document samples

| Row | What native does otherwise |
| --- | --- |
| C-17 | A callback takes one value and a `for` over a list gives no index: `row at y` and `map(fn(r, i))` are loops over indexes |
| C-18 | A word more than `main` takes stops the script with KS_USAGE and exit code 2, where C# ignores it |
| C-19 | The folders of the program are kscript/notes and not Notes or notes, so notes that the C# app kept are not found. The original's name is in its kscript.json, which is not converted yet |
| C-20 | A number with a default of 30.0 shows as 30.0 in the question, and in the board's title as `random 30.0%`, where C# shows 30 |
| C-26 | Two buttons with one text: `press` needs `inside:`, where C# `click` takes the first |
| C-27 | A component written on its own does not draw itself, and a document has no block: a script calls `.terminal`, `.document` or `.ui` |
| C-28 | A file page, index.html, is a route of an entry script |
| C-42 | `kscript worker` needs an entry script, so kscript.json names signup.kscript as `main`, and the package kscript/worker with the service right. The original needs neither. `--stop-when-empty` is `worker once` |
| C-43 | The C# shop keeps its database in memory. With `--service local` it stays, so a second run stops on the unique sku |
| C-44 | A taken unique value is `Validation`, where C# throws `UniqueViolation` |

## Rows sorted later

| Row | What native does otherwise |
| --- | --- |
| A-7 | A test cannot read a file through kscript/io in the sample run: the package needs a `host` grant that the runner does not give (KS_GRANT) |
| A-13 | Text grows past 100 million characters with no Limit error; one value is capped at 2 GB |
| A-136 | No password type with upper and not common: a hidden checked text with a pattern, without the list of common ones |

## The rows of the apps and the rest

The design owner ruled these on 2 January 2027.

| Row | What native does otherwise | How native says it |
| --- | --- | --- |
| B-79 | Models of two files cannot name each other, so Author has no `books` and Book no `loans`: the rows are counted with where. A model has no methods: `since`, `available` and `daysLate` are functions with `self`. Holds while the error says to put the two models in one file; the first to reopen after the move, as C-29 | A file cannot import one that imports it: `check` refuses |
| C-94 | Migrations are kscript/migration blocks. The third of C# only adds users and guests and their links, which native has no tables for | The C# form is not there |
| C-76 | kscript/auth keeps the accounts itself: there is no User model and no `users` setting, and the app's own rows hang on `user.subject` | The C# form is not there |
| C-86 | Making a token asks for the password, so the form has a password box | The form asks |
| C-84 | "Keep me signed in" picks the lifetime: 30 days, out after two without a visit, else an hour | See the moving page |
| C-79 | Sign-up answers the same for a new and a taken address, so C#'s "already taken" message is gone | No message: it behaves so |
| C-80 | Sign-up signs nobody in: signing in right after would show whether the address was taken | No message: it behaves so |
| C-82 | The reset link carries the provider's code in `?code=`, where C# had the token in the path. The code works once and for a short time, and the page sends no referrer to another site or subdomain (read by the security reviewer at 25de364f, libraries 793a9fc9) | The link carries `?code=` |
| C-81 | The provider makes the reset link and writes the mail: the app builds no link from the request and logs none | The C# form is not there |
| C-83 | A password reset ends every session and token and signs nobody in, where C# kept the person signed in | No message: it behaves so |
| C-85 | A refused sign-in looks like a wrong password also after too many tries, so the 429 is a limit of the sample's own with kscript/shared, thirty a minute for each visitor, for sign-in, sign-up, reset and token requests | See the moving page |
| C-47 | A password is hashed with kscript/crypto and its service. The original needs neither | A run without the service is refused |
| C-89 | The parts of the pages are views with plain forms, not components | The C# form is not there |
| C-73 | A secret is compared with `crypto.sameSecret`, which wants 16 characters or more, so the invite code of the sample is longer than C#'s `kscript` | A shorter secret fails |
| C-93 | The two route files are joined by `bootstrap` in main.kscript | The C# form is not there |
| C-61 | A refused request is an exposed error, so the JSON has `error` with the error's name and `message`, where C# wrote the text as `error` | See the moving page |
| C-70 | A socket lists the sites whose pages may open it; one that sends an `Origin` is refused otherwise | The socket is refused |
| C-75 | A page is sent with `default-src 'none'`, so kscript.json gives the chat page `default-src 'self'`, and its script and style are served with `--public public`; C# served the files of the folder as they were | The browser blocks the file |
| C-71 | What a socket keeps is `rooms.keep` with its number, where C# wrote `socket.data` | The C# form is not there |
| C-74 | A PATCH is read back as a Person: a field that a person does not have is dropped, and a field of the wrong type is refused with 422, where C# stored both. A client gets no error for a misspelt field | See the moving page |
| C-53 | A page that is not there, or a press that is refused, gives a reply with its status where `@visit` threw NotFound or Http | See the moving page |
| A-69 | Money carries no exchange rates: kscript/money converts each amount before it is added; a project has no setting of quotes, so they are a settings block of the program | `KS_CURRENCY` |
| B-74 | A program has no global `$cache` and a closure cannot fill one: the sheet passes the values it knows along, and the road minutes are worked out each time. There is no operator of a type: Tally has `plus` | The C# form is not there |
| B-81 | A number of a cell is read with toInt, so 19 digits or more stop with KS_OVERFLOW where C# reads them. Follows A-78 | `KS_OVERFLOW` |
| A-140 | A variable hides a function of the same name, which then cannot be called (KS_CALL); the variable is renamed | `KS_CALL` |
| B-17 | `wait` takes no names, so a misspelt argument name of it cannot be made: `wait(duration: 2s)` is refused too, and the fix `duration` does not run | `wait` takes no names |
| B-83 | input(into:) is terminal.ask, files() is the items of io.list, and trim of one end is a pattern (C-2) | The C# form is not there |
| B-76 | graph.middle gives every node that is as central; C# gives the first | See the moving page |
