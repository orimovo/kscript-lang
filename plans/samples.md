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
| Same | 274 |
| Different on purpose | 25 |
| Gap | 176 |
| Not yet converted | 104 |

## Differences

| Id | Kind | What | Files |
| --- | --- | --- | ---: |
| A-1 | gap, on purpose, ruled by the design owner: a handler that returns has handled it | SILENT: a `catch` whose fallback is null recovers with null; C# lets the failure through | 3 |
| A-2 | gap, on purpose, ruled by the design owner: native-types.md:58, and check is to refuse it where both types are known | SILENT: `in`, contains, indexOf and countOf never match text with a number. C# does: "07" in [5, 7, 9] and ['1'] contains 1 | 2 |
| A-3 | gap, on purpose, ruled by the design owner: language.md:1440, a check warning to come | SILENT: a reversed range such as `3..0` or `3..=1` is empty; C# counts down | 2 |
| A-4 | on purpose, language.md:1231 | `return` inside a block arm leaves the function; C# gave it as the value of the arm. Silent: it compiles and a test that returns early passes | 1 |
| A-5 | gap, gap only for `- 5->abs()` with a space, ruled by the design owner: language.md:78 | SILENT: `- 5->abs()` is 5, the minus joins the number across a space; C# gives -5 | 1 |
| A-6 | gap, missing in kscript/graph, which is to define part(): language.md:1472 | SILENT: `for x in graph` gives the names of the struct's fields, `x in graph` and `graph->contains(x)` look at field names | 3 |
| A-7 | gap, on purpose, a security rule, ruled by the design owner | SILENT: a relative path is taken from the project or granted folder, not the script's folder; io.info of the project folder itself is KS_GRANT | 4 |
| A-9 | gap, on purpose, ruled by the design owner: native-types.md:27 | Silent: a set<T> is sorted. C# keeps the order items first appear | 5 |
| A-10 | gap, gap, ruled by the design owner: a set beside a list is to compare as a set | Silent: a set equals a list with the same items in sorted order. In C# a set is never a list | 1 |
| A-11 | gap, on purpose, ruled by the design owner | Silent: captures[0] of a match is the whole match. In C# captures hold the groups only | 2 |
| A-12 | gap, gap in kscript/money, ruled by the design owner: largest remainder | Silent: allocate of kscript/money gives the left-over unit to the first part, not to the largest fraction | 1 |
| A-13 | gap, with the security reviewer; a value is capped at 2 GB | SILENT: text grows past 100 million characters with no Limit error; one value is capped at 2 GB | 3 |
| A-14 | gap, on purpose, ruled by the design owner: language.md:1251 | `->type()` of a struct is `map`, of a list or set `list`, and a union has none; C# gives the type name | 9 |
| A-15 | gap, on purpose by docs/language.md, Catchable typed boundary | JSON text `"3"` is not read into an int field | 2 |
| A-16 | gap, on purpose for arguments, types, keys and methods; KS_CURRENCY between run-time amounts is a gap | A wrong argument, type, key, method or currency is fatal, so no `catch` or test can take it; C# throws an error that can be caught | 15 |
| A-17 | gap | Errors of a library have their own type and message: GraphError and MaskError where C# has Argument, Type or Format, and other words | 11 |
| A-18 | gap, on purpose, ruled by the design owner: language.md:2264 | Data checked as a struct is not filled with defaults, so a missing defaulted field is one more error | 1 |
| A-19 | gap | There is no csv value type: a block and typed text are text, so ->type() is not csv | 3 |
| A-20 | gap | Reading a column no row reaches is not an error: there is no csv column read | 1 |
| A-21 | gap | A test has no temporary file or folder and writes nothing without --write: KS_GRANT | 2 |
| A-22 | gap | A test cannot fake HTTP without a "service" delegation for kscript/client in kscript.json: the whole file is KS_GRANT | 1 |
| A-23 | worked around | A test gives a setting another value for a case, not a variable of the system: a settings field and `settings.override` | 1 |
| A-24 | gap | i18n.longDuration writes "1 hour, 30 minutes"; C# format_duration writes "1 hour 30 minutes" | 1 |
| A-25 | gap | Text given for an enum must match the member exactly; C# ignores case | 1 |
| A-26 | gap | A missing exchange rate is kscript/money's NoRate; C# adding the money fails as Type | 1 |
| A-27 | gap | A caught error has no status to read: KS_FIELD when typed, KS_KEY when not | 3 |
| A-28 | gap | err->where().calls has no frame for the callback and gives maps; C# err.calls lists each call as text | 1 |
| A-29 | gap | A built-in error type is no value: its fields cannot be listed | 1 |
| A-30 | gap | No kscript.json setting names another entry function; the C# app.main_function is not read | 2 |
| A-31 | gap | A range step of 0, or one from a variable, is refused while compiling; C# throws Argument | 1 |
| A-32 | gap | No trace level, and a test cannot set the level of the log: entries() keeps every level | 3 |
| A-33 | gap | combinations(2) of 1,500 items passes the step limit of a test before find looks at it; there is no lazy combinations | 1 |
| A-34 | gap | No typed graph: `as graph(of:, edge:, directed)` converts nothing and `->type()` does not name the types; an edge is not filled from its record type | 4 |
| A-35 | gap | fromDrawing counts positions in grid places, C# in the characters of the drawing | 1 |
| A-36 | gap | A match of `matches` has no kind | 1 |
| A-37 | gap | A graph written with toJson cannot be read back: its fields are private (KS_PRIVATE) | 1 |
| A-38 | gap | No ->cells() or ->positions_of(), so their errors and messages are not there: reading past a grid is an Index error | 5 |
| A-39 | gap | mask.circle(1) takes the diagonal cells too; C# circle of radius 1 has four | 1 |
| A-40 | gap | A mask symbol cannot be a function or a regex: MaskError `Expected a scalar cell` | 1 |
| A-41 | gap | Money is a 64-bit count of minor units: an amount of 1e28 is KS_OVERFLOW | 1 |
| A-42 | gap | No read of a group by number or computed name that fails with a message listing the groups: a position past the end is KS_INDEX, a missing name is null | 1 |
| A-43 | gap | A checked text keeps no text as it was given: nothing like .group(.., raw) | 2 |
| A-44 | gap | kscript/markdown leaves a javascript: link as its source text. C# writes a link to # | 2 |
| A-45 | gap | Text such as PT1H30M is not a duration | 1 |
| A-46 | gap, on purpose: parity 01-018 | A typed list does not convert what is written to it: `0` into `list<bool>` is KS_TYPE | 1 |
| A-47 | gap | A math.Big writes `{"digits": ..}` as JSON, not a number | 1 |
| A-48 | gap | parseJson refuses a whole number past int (KS_TYPE), so JSON cannot carry a big number in | 1 |
| A-49 | gap | A number too big to keep is MathError (or KS_OVERFLOW for an int), not Limit | 1 |
| A-50 | gap | err.message of a broken rule is `Invalid value type`; the rule message is only in err.errors | 1 |
| A-51 | gap | No type factory and no `try each`, so no error that names every type or function tried | 2 |
| A-52 | gap | No SHA-1, SHA-512, HMAC or constant-time comparison without kscript/crypto, which needs a service and a grant the sample run does not give (KS_GRANT at compile) | 1 |
| A-53 | gap | No key value that signs JSON web signatures; kscript/crypto has functions on PEM text and needs a service and a grant | 9 |
| A-54 | gap | The fake model of kscript/ai needs a service and a grant the sample run does not give | 2 |
| A-55 | gap, on purpose, ruled by the design owner | Too much work is KS_STEP_LIMIT, which no `catch` takes; C# threw a catchable Limit | 1 |
| A-56 | gap | test.near does not say `within X of Y` | 1 |
| A-57 | gap | No matcher for part of a map or of each list item, and no message that names the path | 1 |
| A-58 | gap | terminal.progress draws a bar; no one-line `label (n)` and `DONE` when piped | 1 |
| A-59 | gap | A test cannot type the answers to a question (KS_ASK) | 1 |
| A-60 | gap, on purpose, ruled by the design owner | A trailing comma before a closing bracket on the same line is accepted | 2 |
| A-62 | worked around | Text is never converted to a number: toInt(), or fromForm for a record | 9 |
| A-63 | worked around | A float never becomes an int by itself: ->divFloor | 3 |
| A-64 | on purpose, language.md:1804 | A refused value is the error Type; C# names it Shape or Argument | 9 |
| A-65 | worked around | An exported struct without methods or defaults has no constructor in another file (KS_PRIVATE): a map checked by the result type | 3 |
| A-66 | worked around | DEFECT: `throw if name {` and `throw if f(x) {` do not parse (Expected error fields); with brackets round the condition they do | 3 |
| A-67 | worked around | `throw if condition` alone does not rethrow: `if condition => throw` | 3 |
| A-68 | worked around | No capture(into:): test.output of kscript/test | 3 |
| A-69 | worked around | Money carries no exchange rates: kscript/money converts each amount before it is added; GBP0 + EUR1 is fatal KS_CURRENCY; a project has no setting of quotes, so they are a settings block of the program | 3 |
| A-70 | worked around | A value a rule refuses at a constructor, parameter or binding is fatal; only a typed binding of data with its own catch can test it | 7 |
| A-71 | worked around | A date and time needs an offset: Z is written; C# reads local time | 3 |
| A-72 | worked around | A list literal argument gives its bare words no enum | 2 |
| A-73 | worked around | A range value takes no step, and a loop step is a whole number: map or a loop | 3 |
| A-74 | worked around | A list method's callback gets no position: filter or map over 0..xs.length | 6 |
| A-75 | worked around | No ->each, and a callback cannot write a captured var: a loop | 2 |
| A-76 | worked around, on purpose: parity 01-019 | A test function reads no top-level variable: each top-level loop is a function | 2 |
| A-77 | worked around | A map has no filter or map, and merge takes no function: loops | 2 |
| A-78 | worked around, on purpose: parity 02-009 | int is 64 bits: larger numbers are math.Big, with no %%, ~/ or bits (floor remainder and division are written out, bits as remainder and bitAnd) | 3 |
| A-79 | worked around | The path of a failed field is owner.id, without $. | 2 |
| A-80 | worked around | A checked type has no value: its values read as: a function works it out | 5 |
| A-81 | on purpose, language.md:2264 | Data never takes a default (parsed JSON, typed boundary, fromForm); C# fills it | 2 |
| A-82 | worked around | A map literal takes no computed or interpolated key: ->set | 1 |
| A-83 | worked around | DEFECT: tidy: cannot name a function imported from a file: KS_CALL Unknown function | 1 |
| A-84 | worked around | A type made from a type with tidy: cannot add a check: (KS_CHECK), so it repeats both rules | 1 |
| A-85 | worked around | No positional argument after a named one | 1 |
| A-86 | worked around | A function value takes positional arguments only: KS_LABEL | 1 |
| A-87 | worked around | No only(type), only(releases) or latest() on a list: loops and ->compare | 1 |
| A-88 | worked around | No partition, unique(by:), find(.., last), pick or omit | 1 |
| A-89 | worked around | No parse_query for the text of a query | 1 |
| A-90 | worked around | No cache groups, set_if_absent or clear_group: kscript/cache with tags | 1 |
| A-91 | worked around | == between types that are never equal does not compile (1 and "1"); C# !== answers true | 1 |
| A-92 | worked around | No ->from(type:) or ->to(type:): convert and toJson | 1 |
| A-93 | worked around | No cells(row:, column:, columns, not header, as:): convert(from: csv) with named number columns, kscript/csv decode and code; numbers stay text unless named | 2 |
| A-94 | worked around | ->numbers() is on text only, not on a list | 1 |
| A-95 | worked around | No date_format type whose parse throws Format: calendar.parseDateAs answers null | 1 |
| A-96 | worked around | No range of dates: a while loop | 2 |
| A-97 | worked around | A date has no quarter, week, day_of_year, is_weekend, start_of, since or is_same: kscript/calendar and code | 1 |
| A-98 | worked around | A version 7 uuid gives no timestamp: read from its first 48 bits | 1 |
| A-99 | worked around | No url type: kscript/url, and a new path is written by joining it with the query and fragment | 1 |
| A-100 | worked around | A flag cannot stand before the positional argument it follows in the signature | 1 |
| A-101 | worked around | An error is no value before it is thrown | 2 |
| A-102 | worked around | No err.line or err.calls: err->where() | 1 |
| A-103 | worked around | err.cause on a failure without one is KS_KEY; C# gives null: err->get("cause", null) | 1 |
| A-104 | worked around | A declared error's message cannot name its fields (KS_CONST): the one who throws writes it | 3 |
| A-105 | on purpose, 01-129 | Calling main is the error KS_ENTRY_CALL; C# warns KS5019 | 2 |
| A-106 | worked around | Comparisons do not chain: and | 1 |
| A-107 | worked around | bitAnd and bitOr are kscript/collections; no xor, shift or invert | 1 |
| A-108 | worked around | No **= | 1 |
| A-109 | worked around | A duration has no modFloor or divFloor: % and / with code | 1 |
| A-110 | worked around | A filePath has no folder or segments: text methods | 1 |
| A-111 | worked around | No is_even: ->modFloor(2) | 1 |
| A-112 | worked around | No read of a file as a list of lines: a loop over io.lines | 1 |
| A-113 | worked around | kscript/io has no isFile or isFolder: io.info | 1 |
| A-114 | worked around | `catch T as name => value` does not parse: `err` | 1 |
| A-115 | worked around | No loop.index or loop.last: a loop over 0..length | 1 |
| A-116 | worked around | A for loop has no else: ask for the length first | 1 |
| A-117 | worked around | No `Type->is(value)`: a typed let with catch; whether one type is another is asked with a value | 1 |
| A-119 | worked around | A member named `for`, `catch` or `not` cannot be a bare word: `K.for` | 1 |
| A-120 | worked around | A lazy pipeline has no skip, sum, any, find, sort or combinations: ->toList() first | 1 |
| A-121 | worked around | A type cannot be made on email(domains: ..): a pattern | 1 |
| A-122 | worked around | A graph block writes named values as `: distance 57, lit`, not in brackets | 1 |
| A-123 | worked around | No `+`, `-`, `+=`, `-=` on a graph, no chain on its own line, no positions on add: extend, without, layout with pins | 1 |
| A-124 | worked around | middle gives a list of the nodes that tie | 1 |
| A-125 | worked around | A drawing is not a type (`extends Mask`, a top-level graph block): a function gives the text or mask | 7 |
| A-126 | worked around | No ->cells() and no ->positions_of(): helper functions over the rows | 2 |
| A-127 | worked around | permutations takes no size: take(2) of each and unique | 1 |
| A-128 | worked around | A mask has one size: no squares or rectangles of any size, and diagonal lines are their own mask | 1 |
| A-129 | worked around | A set has no + - += -=: ->union, ->add and ->difference | 1 |
| A-130 | on purpose, language.md:1584 | A library throws its own error (BadRatios, NoRate) where C# threw Argument or Type | 2 |
| A-131 | worked around | A mask is no type: a function returns mask.define or mask.run. The built-in shape square is mask.square(2) under its own name, and of: fn is a changed grid | 10 |
| A-132 | worked around | A struct cannot be read from text by a pattern with named groups: a function finds and converts them | 1 |
| A-133 | worked around | A record has no computed field: a method | 1 |
| A-134 | worked around | A type made from another does not take its functions with self | 1 |
| A-135 | worked around | A type rule cannot name a pattern, list or imported const, and a parameter type takes no rules: the values are written in a named type | 4 |
| A-136 | worked around | No password type with upper and not common: a hidden checked text with a pattern, without the list of common ones | 1 |
| A-137 | worked around | A bare word is no literal of a checked text type: it is quoted | 2 |
| A-138 | worked around | A function cannot be named break: breakCount | 1 |
| A-139 | worked around | No ->pad on text: padEnd of kscript/collections | 1 |
| A-140 | worked around | A variable hides a function of the same name, which then cannot be called (KS_CALL); the variable is renamed | 1 |
| A-141 | worked around, on purpose: parity 03-040 | No `list + list`, `list += list` or `text * n`: flatten, push, repeat | 4 |
| A-142 | worked around, on purpose: parity 01-017 | No `??=`: x = x ?? y | 1 |
| A-143 | worked around | No `\` line continuation in a string: join with + | 1 |
| A-144 | worked around, on purpose: parity 01-125 | A field of a struct cannot be assigned from outside: p = p->set(..) | 1 |
| A-145 | worked around | A parameter, loop variable or callback parameter cannot be changed (KS_IMMUTABLE): copy it to a var | 1 |
| A-146 | worked around | A method that changes `this` cannot be called on a new value such as `B()->bump()` | 1 |
| A-147 | worked around | A struct has no unary minus: a method `negated` | 1 |
| A-148 | on purpose, language.md:79 | A position outside a list is KS_INDEX, not null: read through a function that checks | 1 |
| A-149 | worked around, on purpose: parity 02-005 | A graph is kscript/graph: fromEdges([]) for `graph = []`, `.nodes`, `without` | 1 |
| A-150 | worked around, try each: parity 01-120 | No global type, type made from a type, type factory, `is_a` or `try each`: structs of a union and functions that try in turn | 2 |
| A-151 | worked around, on purpose: parity 02-100 | A value does not know the ones beside it: the list and the place are passed | 2 |
| A-152 | worked around | No count_by, take_while, skip_while, common(least), common(by:), difference(by:) or permutations(n): functions of the test | 1 |
| A-153 | worked around | No variance or mode | 1 |
| A-154 | gap | The rates of kscript/money imply a third pair through their base; C# converts only a quoted pair | 1 |
| A-155 | on purpose, language.md:1428 | `!x` and `x->!method()` are not written: `not` and `!=` | 1 |
| A-156 | gap, to be catchable, ruled by the design owner | A rule broken by a value that is not a constant, at a constructor or `->set`, is fatal inside try/catch Type | 1 |
| A-157 | worked around | So a refused result is tested with a typed `let` and its own catch | 2 |
| B-1 | gap, gap, ruled by the design owner: check finds what follows from a known type | `check` accepts an operation that the type of a value does not have, and only the run stops: C# check reports it. Ruled a fault (design, part A: error from check) | 3 |
| B-2 | gap, gap, ruled by the design owner: check finds what follows from constants | `check` accepts an operation on constants that always fails. Ruled a fault (design, part B) | 2 |
| B-3 | gap, gap, ruled by the design owner: a warning for a written map; an error in a catch that names the error type | `check` says nothing of a key that a written map does not have. Ruled a fault (design, part C: warning) | 4 |
| B-4 | gap, fault, ruled by the design owner: fix now (language.md, Declared fields only) | `->set` of a field that a struct does not declare is accepted and the field is dropped without a word. Ruled a fault, fix now (design) | 6 |
| B-5 | gap, on purpose, ruled by the design owner: .name is a function value (language.md:129) and the parameters of main are the arguments of the command | `check` accepts `.name` with nothing to read it from, and `main` with two parameters, which only the run refuses | 5 |
| B-6 | gap, gap, ruled by the design owner: check warns when a catch names an error that nothing declares or throws | A retired error name is accepted in `catch` | 3 |
| B-7 | gap, on purpose, ruled by the design owner: native spellings (language.md:935, :1493, :2621); `total + 1` alone is still open | Spellings that C# refuses are part of native: `let`, `var`, a trailing comma, `string?` as a field type, `$name` and `{name}` as plain text in quotes, and arithmetic as a statement of its own | 16 |
| B-8 | gap, ruled by the design owner: a wrong @param name should warn; two types in a file, an unhandled throw and a deprecated comment are on purpose | Where C# warns, native says nothing, or warns of something else: unused parameters, unused imports, deprecated calls, a doc comment for a parameter there is not, two types in a file, unhandled throws, unknown or misspelt error types | 34 |
| B-9 | gap, ruled by the design owner: -2 ** 2 should warn (language.md:78); the rest is on purpose (native-types.md:58, language.md:1493, :28) | Where C# warns of a trap in the spelling, native says nothing: a duration in quotes, `//` read as division, single quotes with `$name`, needless double quotes, `flag: true`, `-2 ** 2`, and adding before `%` | 7 |
| B-10 | gap, on purpose, ruled by the design owner: language.md:2517; methods inside a type are R-6 | There is no `factory:`, `try each`, `value:` rule or method signature on a type, so these mistakes cannot be made. The files are refused for the spelling, which proves nothing | 19 |
| B-11 | gap, on purpose, ruled by the design owner: language.md:2517 | A value has no neighbours (`.ahead`, `.behind`): the files read a field the struct does not have | 3 |
| B-12 | gap, on purpose, ruled by the design owner: language.md:2517; render is a library matter | There are no `extend` blocks and no planned statements such as `render` | 6 |
| B-13 | gap, on purpose, ruled by the design owner: native-types.md:58, and text takes no minus | Native refuses, at check and at run, what C# only warned about or ran | 44 |
| B-14 | gap, fault, ruled by the design owner for syntax errors: the span belongs at the end of the unfinished line; other places not ruled | The same mistake is reported at another place: mostly at the end of the line or the start of the next one, at the `import` rather than its path, or at the declaration rather than the field | 59 |
| B-15 | gap, gap, ruled by the design owner: an unknown label names the nearest parameter and offers a fix | Native offers a fix for only a few mistakes, and its errors carry other or no replacement | 131 |
| B-20 | worked around, gap, ruled by the design owner: a list literal and a let of one get their item type; a var gets a message that says to write the type | A function with `self` called as a method refuses named arguments (`This method takes positional values`), so it is called as a function | 10 |
| B-21 | worked around | `common` has no `by:` and no `least`: the file declares a function with the same parameters | 11 |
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
| B-30 | worked around, ruled by the design owner: `lines()` is a gap, a last line break makes no extra item; `test.output` keeps its newline on purpose | `->lines()` of a text that ends in a line break gives an empty last line, and `test.output` keeps the last line break: both are trimmed first | 2 |
| B-31 | worked around, ruled by the design owner: on purpose, no `|>` (AGENTS.md) | There is no `|>` pipe: the function is called | 2 |
| B-32 | worked around, ruled by the design owner: on purpose, if the message names the first import | A file is imported once, not also a second time for one of its names: `KS_DUPLICATE_IMPORT` | 1 |
| B-33 | worked around | There is no `expect_error(contains:)`: `try`, `catch` and asserts on the error | 1 |
| B-34 | gap, ruled by the design owner: on purpose, a date is a day and that text a moment (native-types.md:119) | A `date` does not read a timestamp such as `2026-11-20T10:00:00Z` from data: `KS_DATE` | 1 |
| B-35 | gap, documented: types.md, data from outside may not leave it out | A field with a default is required in data from outside, so one problem more is reported than on C# | 1 |
| B-40 | gap, ruled by the design owner: a full store is a fault of kscript/cache to repair, the cost of a put must not grow with the entries; 256 entries, texts and explicit time are on purpose | `put` on a full store of kscript/cache takes time with its size: it reads and sorts every key. Goal: 500 new keys on a full store in 104,000 steps (about twice what they cost with room); today 4,168,528 at 256 entries. The store also holds at most 256 entries (C#: 10,000), texts only, takes the time and the life of each, and has no lazy `remember` | 1 |
| B-41 | worked around, ruled by the design owner: on purpose, as A-108 and A-142 | No `**=` and no `??=` | 1 |
| B-42 | worked around, ruled by the design owner: on purpose, as A-106; the message should name `and` | Comparisons do not chain | 1 |
| B-43 | worked around, ruled by the design owner: on purpose, as A-73 | A range with a step is written only in a `for` loop, not as a value | 1 |
| B-44 | worked around, ruled by the design owner: on purpose, two types that can never be equal | Values of two types cannot be compared, also by `===`: one is typed `any` | 1 |
| B-45 | worked around, ruled by the design owner: on purpose, as A-63; the message should name divFloor | `/=` of a whole number gives a float that it cannot hold: `divFloor` | 1 |
| B-46 | worked around, ruled by the design owner: on purpose, `?.` is about a null receiver, a missing key is read with ->get, as A-103 | `?.` of a key that a map does not have stops with KS_KEY: `->get` | 1 |
| B-47 | worked around, ruled by the design owner: on purpose, as A-51 and A-150 | There is no `try each`: a function and `catch` | 1 |
| B-48 | worked around | A number is `int` or `float`, not `number` | 1 |
| B-49 | worked around, ruled by the design owner: on purpose (AGENTS.md) | There is no `->!` negation and no `guard`: `not` and `if not` | 1 |
| B-50 | worked around, ruled by the design owner: on purpose, the memory budget of the run is the limit (security.md); not a parity matter | `test.within` has no limit on the bytes allocated a run (`budget(allocates:)`); its `memory:` bounds what is held, so no limit on allocation is checked | 2 |
| B-51 | gap, gap, ruled by the design owner: a line break at the very end makes no extra item | `->lines()` of a text that ends in a line break gives an empty last line, so a test that reads a script's lines sees one more | 1 |
| B-52 | worked around | `echo` of a list prints it in brackets, where C# prints its items with commas: `->join(', ')` | 1 |
| B-53 | worked around | There is no `as` cast: `->toInt()` | 1 |
| B-54 | worked around | `->highlight()` is `md.highlight(code, language)` of kscript/markdown, which gives a whole `<pre><code>` block | 1 |
| B-55 | gap | kscript/markdown highlights few tokens, with its own classes (`keyword`, `string`, `number`, `comment`): no functions, types, variables, operators, interpolation or HTML attributes; an unknown language is not refused, and its name is matched by case | 8 |
| B-57 | gap | A service image must be pinned by SHA-256: `redis:7` is refused | 1 |
| B-58 | gap, on purpose: values stay values (language.md, Methods on their own line) | A setup is a value: another variable that holds it does not see a change | 1 |
| B-59 | worked around | A provider takes the setup and gives it back; `Setup` has no `root:` | 1 |
| B-62 | gap | Text that reads as true or false, or as a number, is not converted where a parameter asks for a bool or a number | 2 |
| B-63 | gap | A callback block that is empty, or never returns a value, is accepted by check and run | 2 |
| B-64 | gap | `not header` with `from: json` is accepted and does nothing | 1 |
| B-65 | gap | The retired `->json()` and `->to_csv()` are unknown methods with no word of `->convert` | 2 |
| B-66 | gap | There is no `csv` type and no `->cells()`, `->rows()` or `->column()`: the scripts keep that spelling and are refused for it, which proves nothing | 11 |
| B-67 | gap | A grid or a text has no `->shapes()`: kscript/mask finds drawn shapes only | 3 |
| B-68 | gap | A `null` symbol of a mask has no word of `any`: it is refused as `Expected a scalar cell` | 2 |
| B-69 | gap, gap, ruled by the design owner: check finds what follows from a known type | `check` says nothing of a wrong argument to `common` or `union`, nor of a callback with no value: only the run stops | 1 |
| B-60 | worked around | A mistake that native refuses when it checks cannot stand in a test file: each is a script of its own, which the test asks about with `test.cli` or `test.run`; there is no `expect_error` | 5 |
| S-2 | gap | An imported interface cannot use set<T>, as a field or inside a method: KS_TYPE, unknown or private type | 13 |
| S-3 | gap, a gap in the message, agreed; it must never show a hidden value | A value that fails its type says only `Invalid value type`; C# lists each item and the type's message. Native has them in err.errors, and an `else` message cannot name the value | 2 |
| P-1 | on purpose, 15-115 | A speed limit of a test is counted in steps, about twice what the run takes now, not in milliseconds | 10 |
| P-2 | on purpose, 02-021 | Money prints as its literal, GBP12.50 and -GBP12.50 | 2 |
| R-1 | worked around, gap, ruled by the design owner: such a const should be visible (language.md:2185), and say why when it is not | A top-level const holding a list or a fenced block is `Unknown name` inside a fn | 10 |
| R-2 | worked around, on purpose, with a better message, ruled by the design owner: language.md:24 | A struct read from a map without a value type loses its operators: KS_OPERATOR at run time. `map<V>` keeps them | 1 |
| R-3 | worked around, no format on date is on purpose (native-types.md:176); that the calendar takes no date is a gap of kscript-libraries | kscript/calendar does not take a native date, and a date has no format of its own | 6 |
| L-1 | worked around, gap: the design owner accepts the short form (1 January) | A method cannot write a field of `this` or an item of it; it assigns `this = this->set(..)`. The C# samples write a field directly on 18 lines and an item of one on 8, in 10 files (counted by pattern) | 10 |
| R-4 | on purpose, parity 02-034, ruled by the design owner; a better message is to come | A duration has no `iso()`: ISO text is written "PT{d.seconds}S", the same length of time spelled another way | 3 |
| R-5 | worked around, on purpose, ruled by the design owner: language.md:518 | No `construct`: a function builds the value, and the field it computes is `private set` with no default, so no other file can skip it | 3 |
| R-6 | worked around, gap to close, ruled by the design owner | A checked text type has no methods of its own: they are functions with `self` | 12 |
| R-7 | worked around, on purpose: parity 03-034 | `xs[-1]` is written `xs->last()` | 3 |
| R-8 | worked around, gap to close, ruled by the design owner, who overturns parity 03-049 | A list has no `min` or `max`: `sortBy` and `first` or `last` | 10 |
| R-9 | worked around, gap to close, ruled by the design owner | Several sort keys are one stable `sortBy` each, not a list as the key | 3 |
| R-10 | worked around, helpers go to kscript/collections; `sum(.field)` and `as set` are on purpose and get better messages | No `scan`, `group_by`, `to_map`, `positions_of`, `reduce`, `flat_map`, `reject`, `all`, `sum(.field)` or `as set`: loops, `filter`, `map`, `unique` or kscript/collections | 26 |
| R-11 | worked around, on purpose: parity 02-095 | `operator +` and `*` are `plus` and `times` on a struct | 5 |
| R-12 | worked around, on purpose, ruled by the design owner: language.md:2556 | `cells(as: T)` is `convert(from: csv)` of kscript/convert with a typed `let` | 1 |
| R-13 | worked around, on purpose: parity 02-038 | No month literal `1mo`: `calendar.addMonths` | 1 |
| R-14 | worked around, on purpose: parity 02-017 | `~/` and `%%` are `->divFloor` and `->modFloor` | 5 |
| R-15 | worked around, on purpose: parity 02-014 | `->sqrt()` and `->round(places)` are `sqrt` and `round` of kscript/math | 2 |
| R-16 | worked around, on purpose: parity 02-091 | A factory choosing among subtypes is one checked type with a function for each question; a token's neighbour, C# `.behind`, is passed in | 6 |
| R-17 | worked around, on purpose: parity 03-034 | Native stops where C# gave null, past the end of a list or on a nullable result, so a bound check or `??` is written | 2 |
| C-1 | on purpose, docs/language.md:28, ruled by the design owner | `%%` is `->modFloor` | 1 |
| C-2 | worked around, ruled by the design owner: libraries. trimEnd and capitalize for kscript/collections, clamp for kscript/math; padEnd is there on purpose | Text has no `padEnd`, `trimEnd`, `count` or `capitalize`, a number no `clamp`, and `toInt` no default: kscript/collections, a regex, `chars()`, slices, comparisons and `catch` | 3 |
| C-3 | worked around, gap, ruled by the design owner: float gets round(places) | `round` of a float takes no number of places: `math.round(x, places: 1)` of kscript/math | 2 |
| C-4 | worked around, gap in the test report, ruled by the design owner. The runner of #989 fills {} in the sentence with the row | The rows of `@cases` all report the `///` name of the function, so a table of cases cannot name each row's test: one function for each row | 1 |
| C-5 | on purpose, docs/debugging.md:52, ruled by the design owner | A log line is on standard error and not in the output: the test reads `run.errors`, where C# reads the output | 2 |
| C-6 | gap, a gap of kscript-libraries, ruled by the design owner: terminal.clear() | A terminal cannot be cleared: no `clear`, and kscript/terminal removes control characters. The animation prints one board under the other | 1 |
| C-7 | on purpose, docs/language.md:1493, ruled by the design owner: text is text | Styled text is a value and not a string: a line is `terminal.row` of parts, and a menu gives the chosen label, looked up in the map | 1 |
| C-8 | on purpose, docs/desktop.md:28, ruled by the design owner | A window is `ui.window(state, view)` with a handler for each change, not a block with its own variables, `bind:`, `toggle:` and `Timer`. A component is a function that returns an element | 4 |
| C-9 | on purpose, docs/cache.md:28, ruled by the design owner: a matter of the library | kscript/cache is memory only, so nothing kept by `cache(file)` outlasts a run. The count of views is a file in the cache folder | 1 |
| C-10 | on purpose, docs/settings.md:99, ruled by the design owner: a matter of the library | No `user_config`: a person's own config.json is not laid over the settings. The script reads it from the config folder itself | 1 |
| C-11 | on purpose, docs/storage.md:3, ruled by the design owner | `storage(data)` is `io.app("data")` of kscript/io, and it keeps text: a value with a default is read with `readOrNull` and `parseJson` | 1 |
| C-12 | on purpose, docs/documents.md:3, ruled by the design owner | A document is built by calls and saved by hand with kscript/pdf, kscript/word and kscript/io, which needs `--edit .`. There is no `Document(template:, to:) { .. }` block | 4 |
| C-13 | on purpose, docs/documents.md:3, ruled by the design owner: a field is text | kscript/invoice prints the Markdown marks of a description or an address: `**Life Lab Ltd**`, where C# prints Life Lab Ltd in bold | 1 |
| C-14 | on purpose, docs/native-types.md:119, ruled by the design owner: the field is a date | kscript/invoice takes a date only as 2026-11-20, not as `20 November 2026` | 1 |
| C-15 | gap, a gap of kscript-libraries, ruled by the design owner, low | The abstract of a document is plain text: it takes no maths | 1 |
| C-16 | on purpose, docs/language.md:1493, ruled by the design owner | Single-quoted text keeps `\n` as two characters: such a text is double-quoted | 2 |
| C-17 | worked around, sent to the design owner | A callback takes one value and a `for` over a list gives no index: `row at y` and `map(fn(r, i))` are loops over indexes | 2 |
| C-18 | worked around, sent to the design owner | A word more than `main` takes stops the script with KS_USAGE and exit code 2, where C# ignores it | 1 |
| C-19 | worked around, sent to the design owner | The folders of the program are kscript/notes and not Notes or notes, so notes that the C# app kept are not found. The original's name is in its kscript.json, which is not converted yet | 1 |
| C-20 | worked around, sent to the design owner | A number with a default of 30.0 shows as 30.0 in the question, and in the board's title as `random 30.0%`, where C# shows 30 | 1 |
| C-21 | on purpose, docs/documents.md:3, ruled by the design owner | A number in a table is written as it is, 12400, where C# writes 12,400: digits are grouped by asking, with i18n.number of kscript/i18n | 1 |
| C-22 | gap, a fault of kscript/document, ruled by the design owner | A BibTeX entry loses its volume, number and pages in the references (PDF, Word and LaTeX), where C# writes 223(4):120–123 and 10:1–35. A title keeps its TeX quote marks, ``Life'' | 1 |
| C-23 | on purpose, docs/testing.md:532 | Native needs `--read` even to ask whether a name is a file, and C# asks without. The person has to grant it: `kscript life.kscript NAME --read .`. The test gets `--read` for the folder of the sample | 2 |
| C-24 | gap, sent to the design owner | `hidden={false}` leaves the space before it: native writes `<ol >` where C# writes `<ol>`. A browser reads both alike | 2 |
| C-25 | on purpose, docs/security.md:659, agreed by the coordinator and the security reviewer | A site needs `"listen": true` on kscript/routes, which the person grants. C# asks for nothing | 2 |
| C-26 | worked around, sent to the design owner | Two buttons with one text: `press` needs `inside:`, where C# `click` takes the first | 1 |
| C-27 | worked around, sent to the design owner | A component written on its own does not draw itself, and a document has no block: a script calls `.terminal`, `.document` or `.ui` | 4 |
| C-28 | worked around, sent to the design owner | A file page, index.html, is a route of an entry script | 1 |

## Added files

Needed by a conversion, with no original:

- `samples/components/main.kscript`: The page of the C# sample is index.html, a file page, which native has no form of
- `samples/scripts/tests/mistakes/argument-kinds/by-empty.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/by-function.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/by-map.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/by-number.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-block.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-function.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-list.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-map.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-text.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/count-word.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/each-no-return.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-flag.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-function.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-map-lines.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-map.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-number.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/least-text.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/map-no-return.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/map-text.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/union-map.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/union-number.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/argument-kinds/union-text.kscript`: argument-kinds.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/csv-of-text.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/header-json.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/json-method.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/no-direction.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/read-list.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/convert/to-csv-method.kscript`: convert.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/bare-row.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/broken.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/column-and-columns.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/header-false.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/name-no-header.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/no-column.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/old-column.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/old-rows.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/ragged.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/read-text.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/row-and-rows.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/row-columns.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/row-past.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/csv-values/rows-columns.kscript`: csv-values.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/grid-shapes/no-of.kscript`: grid-shapes.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/grid-shapes/repeated.kscript`: grid-shapes.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/sad-path/types/private-access-account.kscript`: private-access.kscript imports the type from it: on native a private field belongs to the file that declares it, so only a second file can be refused (B-29)
- `samples/scripts/tests/mistakes/text-arguments/label-bool.kscript`: text-arguments.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/text-arguments/label-made.kscript`: text-arguments.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/text-arguments/label-number.kscript`: text-arguments.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/text-arguments/label-text.kscript`: text-arguments.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/text-arguments/score.kscript`: text-arguments.test.kscript checks or runs it: one script of the original
- `samples/scripts/tests/mistakes/text-arguments/tree-null.kscript`: text-arguments.test.kscript checks or runs it: one script of the original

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
| `samples/components/_components/recipe-card.kscript` | file | yes | yes | gap (C-24, C-27, C-8) |
| `samples/components/book.kscript` | file | yes | yes | same (C-27) |
| `samples/components/desktop.kscript` | file | yes | yes | different on purpose (C-27, C-8) |
| `samples/components/lib/recipes.kscript` | file | yes | yes | same (R-1) |
| `samples/components/print.kscript` | file | yes | yes | same (C-27) |
| `samples/components/tests/recipe-card.test.kscript` | test | yes, 3 of 3 | yes | gap (C-24, C-25, C-26) |
| `samples/data/database/migrations/2026_11_22_114149_create_shop.kscript` | file | yes | no | not yet converted |
| `samples/data/database/seeders/products.kscript` | file | yes | no | not yet converted |
| `samples/data/models/order.kscript` | file | yes | no | not yet converted |
| `samples/data/models/product.kscript` | file | yes | no | not yet converted |
| `samples/data/models/stocked.kscript` | file | yes | no | not yet converted |
| `samples/data/shop.kscript` | file | yes | no | not yet converted |
| `samples/data/tests/product.test.kscript` | test | yes, 6 of 6 | no | not yet converted |
| `samples/data/types/order-status.kscript` | file | yes | no | not yet converted |
| `samples/documents/invoice.kscript` | file | yes | yes | different on purpose (C-12, C-13, C-14, C-16) |
| `samples/documents/letter.kscript` | file | yes | yes | different on purpose (C-12, C-16) |
| `samples/documents/paper.kscript` | file | yes | yes | gap (C-12, C-15, C-22) |
| `samples/documents/report.kscript` | file | yes | yes | different on purpose (C-12, C-21, C-3) |
| `samples/http-app/api.kscript` | file | yes | no | not yet converted |
| `samples/http-app/controllers/people.kscript` | file | yes | no | not yet converted |
| `samples/http-app/middleware/security.kscript` | file | yes | no | not yet converted |
| `samples/http-app/requests/new-person.kscript` | file | yes | no | not yet converted |
| `samples/http-app/requests/people-query.kscript` | file | yes | no | not yet converted |
| `samples/http-app/routes.kscript` | file | yes | no | not yet converted |
| `samples/http-app/types/person.kscript` | file | yes | no | not yet converted |
| `samples/life-lab/components/stat.kscript` | file | yes | yes | different on purpose (C-8) |
| `samples/life-lab/desktop.kscript` | file | yes | yes | different on purpose (C-17, C-2, C-8) |
| `samples/life-lab/lib/life.kscript` | file | yes | yes | different on purpose (C-1, C-17, C-2, C-3, R-1, R-10, R-7, R-8) |
| `samples/life-lab/life.kscript` | file | yes | yes | gap (C-18, C-2, C-20, C-23, C-5, C-6, C-7, R-1, R-10, R-8) |
| `samples/life-lab/tests/life.test.kscript` | test | yes, 26 of 26 | yes | different on purpose (C-23, C-4, C-5) |
| `samples/programs/calculator/evaluator.kscript` | file | yes | yes | same (R-10, R-14, R-15, R-8) |
| `samples/programs/calculator/main.kscript` | program | yes | yes | gap (L-1, R-15, S-3) |
| `samples/programs/calculator/parser.kscript` | file | yes | yes | same (L-1, R-16, R-17) |
| `samples/programs/calculator/types/node-kind.kscript` | file | yes | yes | same |
| `samples/programs/calculator/types/node.kscript` | file | yes | yes | same |
| `samples/programs/diff/distance.kscript` | file | yes | yes | same (R-8, R-9) |
| `samples/programs/diff/lines.kscript` | file | yes | yes | same (R-8) |
| `samples/programs/diff/main.kscript` | program | yes | yes | same (R-10) |
| `samples/programs/diff/packing.kscript` | file | yes | yes | same (R-8) |
| `samples/programs/diff/types/change-kind.kscript` | file | yes | yes | same |
| `samples/programs/diff/types/change.kscript` | file | yes | yes | same |
| `samples/programs/diff/types/parcel.kscript` | file | yes | yes | same |
| `samples/programs/ledger/ledger.kscript` | file | yes | yes | same (R-10, R-2, R-8) |
| `samples/programs/ledger/main.kscript` | program | yes | yes | different on purpose (P-2, R-1, R-10, R-12, R-13, R-3, R-4, R-7, R-8) |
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
| `samples/programs/pathfinder/main.kscript` | program | yes | yes | same (L-1) |
| `samples/programs/pathfinder/search.kscript` | file | yes | yes | same (R-10, R-17) |
| `samples/programs/pathfinder/types/heap.kscript` | file | yes | yes | same (L-1, R-14) |
| `samples/programs/pathfinder/types/terrain.kscript` | file | yes | yes | same |
| `samples/programs/planner/main.kscript` | program | yes | yes | same (L-1, R-10) |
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
| `samples/programs/sudoku/main.kscript` | program | yes | yes | gap (S-2) |
| `samples/programs/sudoku/reader.kscript` | file | yes | yes | gap (R-10, S-2) |
| `samples/programs/sudoku/solver.kscript` | file | yes | yes | gap (S-2) |
| `samples/programs/sudoku/types/board.kscript` | file | yes | yes | gap (R-10, R-14, S-2) |
| `samples/programs/sudoku/types/solution.kscript` | file | yes | yes | gap (S-2) |
| `samples/programs/tests/calculator.test.kscript` | test | yes, 3 of 3 | yes | gap (P-1, S-3) |
| `samples/programs/tests/diff.test.kscript` | test | yes, 4 of 4 | yes | different on purpose (P-1) |
| `samples/programs/tests/ledger.test.kscript` | test | yes, 2 of 2 | yes | different on purpose (P-1, P-2, R-4) |
| `samples/programs/tests/library.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/pathfinder.test.kscript` | test | yes, 3 of 3 | yes | different on purpose (P-1) |
| `samples/programs/tests/planner.test.kscript` | test | yes, 3 of 3 | yes | different on purpose (P-1) |
| `samples/programs/tests/routes.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/spreadsheet.test.kscript` | test | yes, 3 of 3 | no | not yet converted |
| `samples/programs/tests/sudoku.test.kscript` | test | yes, 2 of 2 | yes | gap (P-1, S-2) |
| `samples/programs/tests/warehouse.test.kscript` | test | yes, 4 of 4 | yes | gap (P-1, R-5, S-2) |
| `samples/programs/warehouse/main.kscript` | program | yes | yes | gap (L-1, R-10, R-5, S-2) |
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
| `samples/scripts/errors/order-not-found.kscript` | file | yes | yes | same (A-104) |
| `samples/scripts/errors/out-of-stock.kscript` | file | yes | yes | same (A-104) |
| `samples/scripts/imports.kscript` | file | yes | yes | same (B-31, B-32) |
| `samples/scripts/lib/awards.kscript` | file | yes | yes | same |
| `samples/scripts/lib/bookmarks.kscript` | file | yes | yes | same |
| `samples/scripts/lib/limits.kscript` | file | yes | yes | same |
| `samples/scripts/lib/strings.kscript` | file | yes | yes | same |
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
| `samples/scripts/oldest.kscript` | file | yes | yes | same |
| `samples/scripts/repos.kscript` | file | yes | no | not yet converted |
| `samples/scripts/tests/highlight.test.kscript` | test | yes, 10 of 10 | yes | gap (B-54, B-55) |
| `samples/scripts/tests/language/block-functions.test.kscript` | test | yes, 8 of 8 | yes | same (A-75, R-10) |
| `samples/scripts/tests/language/boolean-negation.test.kscript` | test | yes, 4 of 4 | yes | different on purpose (A-155, A-68, A-91) |
| `samples/scripts/tests/language/builtin-api.test.kscript` | test | yes, 7 of 7 | yes | gap (A-21, A-22, A-23, A-74, A-88, A-89, A-90, R-10) |
| `samples/scripts/tests/language/calendar-helpers.test.kscript` | test | yes, 8 of 8 | yes | gap (A-24, A-71, A-97, A-98, A-99, R-3) |
| `samples/scripts/tests/language/call-binding.test.kscript` | test | yes, 5 of 5 | yes | same (A-85, A-86) |
| `samples/scripts/tests/language/catch-propagation.test.kscript` | test | yes, 4 of 4 | yes | gap (A-1) |
| `samples/scripts/tests/language/checkout-workflow.test.kscript` | test | yes, 6 of 6 | yes | gap (A-26, A-64, A-69, A-70) |
| `samples/scripts/tests/language/collections.test.kscript` | test | yes, 8 of 8 | yes | gap (A-2, A-74, A-87, R-8, R-9) |
| `samples/scripts/tests/language/computed-keys.test.kscript` | test | yes, 7 of 7 | yes | gap (A-16, A-82) |
| `samples/scripts/tests/language/computed-values.test.kscript` | test | yes, 9 of 9 | yes | different on purpose (A-64, A-70, A-80) |
| `samples/scripts/tests/language/control-flow.test.kscript` | test | yes, 8 of 8 | yes | same |
| `samples/scripts/tests/language/convert.test.kscript` | test | yes, 11 of 11 | yes | gap (A-19, A-92, A-93, R-1) |
| `samples/scripts/tests/language/csv-values.test.kscript` | test | yes, 23 of 23 | yes | gap (A-19, A-20, A-21, A-93, A-94, R-1) |
| `samples/scripts/tests/language/dates-and-durations.test.kscript` | test | yes, 4 of 4 | yes | different on purpose (A-71, A-95, A-96, R-3, R-4) |
| `samples/scripts/tests/language/declaration-blocks.test.kscript` | test | yes, 3 of 3 | yes | different on purpose (A-101, A-62, A-64, A-70) |
| `samples/scripts/tests/language/declaration-catches.test.kscript` | test | yes, 8 of 8 | yes | same |
| `samples/scripts/tests/language/dispatch-workflow.test.kscript` | test | yes, 5 of 5 | yes | gap (A-14, A-62, A-64, A-70, A-81, R-10) |
| `samples/scripts/tests/language/documented-constants.test.kscript` | test | yes, 3 of 3 | yes | same (A-62, R-1) |
| `samples/scripts/tests/language/dynamic-dispatch.test.kscript` | test | yes, 5 of 5 | yes | gap (A-16) |
| `samples/scripts/tests/language/entry-function.test.kscript` | test | yes, 8 of 8 | yes | gap (A-105, A-30) |
| `samples/scripts/tests/language/entry/greet.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/entry/no-parameters.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/entry/renamed/start.kscript` | file | yes | yes | gap (A-30) |
| `samples/scripts/tests/language/entry/tools.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/entry/uses-tools.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/enum-words-and-fields.test.kscript` | test | yes, 2 of 2 | yes | same |
| `samples/scripts/tests/language/enums-and-flags.test.kscript` | test | yes, 8 of 8 | yes | gap (A-100, A-25, A-64, A-70, A-72) |
| `samples/scripts/tests/language/error-fields.test.kscript` | test | yes, 4 of 4 | yes | gap (A-101, A-102, A-103, A-27, A-28, A-29) |
| `samples/scripts/tests/language/errors-and-imports.test.kscript` | test | yes, 5 of 5 | yes | gap (A-104, A-27) |
| `samples/scripts/tests/language/errors/too-long.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/expression-operators.test.kscript` | test | yes, 11 of 11 | yes | gap (A-106, A-107, A-108, A-109, A-2, A-3, A-73, A-96, R-14) |
| `samples/scripts/tests/language/extension-methods.test.kscript` | test | yes, 3 of 3 | yes | same |
| `samples/scripts/tests/language/extensions/calendar.kscript` | file | yes | yes | same (R-3) |
| `samples/scripts/tests/language/fast-calls.test.kscript` | test | yes, 10 of 10 | yes | gap (A-16, A-63, A-74, R-10) |
| `samples/scripts/tests/language/fast-loops.test.kscript` | test | yes, 3 of 3 | yes | same (A-76) |
| `samples/scripts/tests/language/fast-numbers.test.kscript` | test | yes, 9 of 9 | yes | same (A-63, A-78) |
| `samples/scripts/tests/language/fast-record-reads.test.kscript` | test | yes, 3 of 3 | yes | same |
| `samples/scripts/tests/language/file-paths.test.kscript` | test | yes, 9 of 9 | yes | gap (A-110, A-111, A-112, A-113, A-5, A-63, A-7) |
| `samples/scripts/tests/language/functions.test.kscript` | test | yes, 8 of 8 | yes | same (A-74, A-75, R-10) |
| `samples/scripts/tests/language/graphs.test.kscript` | test | yes, 38 of 38 | yes | gap (A-122, A-123, A-124, A-125, A-17, A-34, A-35, A-36, A-37, A-6, R-1) |
| `samples/scripts/tests/language/grid-cells.test.kscript` | test | yes, 16 of 16 | yes | gap (A-126, A-127, A-38, A-74, R-1, R-10) |
| `samples/scripts/tests/language/grid-shapes.test.kscript` | test | yes, 13 of 13 | yes | gap (A-125, A-126, A-128, A-17, A-39, A-40, R-1) |
| `samples/scripts/tests/language/guarded-errors.test.kscript` | test | yes, 5 of 5 | yes | same (A-66, A-68) |
| `samples/scripts/tests/language/guards-and-inline-catch.test.kscript` | test | yes, 7 of 7 | yes | gap (A-1, A-114) |
| `samples/scripts/tests/language/imported-records.test.kscript` | test | yes, 2 of 2 | yes | same |
| `samples/scripts/tests/language/inventory-catch-filters.test.kscript` | test | yes, 5 of 5 | yes | same (A-67) |
| `samples/scripts/tests/language/iteration-boundaries.test.kscript` | test | yes, 5 of 5 | yes | gap (A-115, A-116, A-3, A-31, A-73) |
| `samples/scripts/tests/language/joined-types.test.kscript` | test | yes, 6 of 6 | yes | gap (A-117, A-156, A-157, A-18, A-64, A-70) |
| `samples/scripts/tests/language/keyword-enum-values.test.kscript` | test | yes, 5 of 5 | yes | same (A-119, A-72) |
| `samples/scripts/tests/language/lazy-sequences.test.kscript` | test | yes, 3 of 3 | yes | gap (A-120, A-33, A-74) |
| `samples/scripts/tests/language/license-issuer-guards.test.kscript` | test | yes, 5 of 5 | yes | same (A-68) |
| `samples/scripts/tests/language/list-transformations.test.kscript` | test | yes, 5 of 5 | yes | same (R-10) |
| `samples/scripts/tests/language/logging-levels.test.kscript` | test | yes, 3 of 3 | yes | gap (A-32) |
| `samples/scripts/tests/language/mail-routing.test.kscript` | test | yes, 5 of 5 | yes | different on purpose (A-157, A-64, A-70) |
| `samples/scripts/tests/language/manifest-error-recovery.test.kscript` | test | yes, 5 of 5 | yes | gap (A-14, A-15, A-64, A-66) |
| `samples/scripts/tests/language/map-updates.test.kscript` | test | yes, 7 of 7 | yes | same (A-77, R-10) |
| `samples/scripts/tests/language/masks.test.kscript` | test | yes, 40 of 40 | yes | gap (A-131, A-17) |
| `samples/scripts/tests/language/methods-through-imports.test.kscript` | test | yes, 2 of 2 | yes | same |
| `samples/scripts/tests/language/money-arithmetic.test.kscript` | test | yes, 5 of 5 | yes | gap (A-12, A-130, A-16) |
| `samples/scripts/tests/language/money-conversion.test.kscript` | test | yes, 11 of 11 | yes | gap (A-130, A-154, A-16, A-41, A-69) |
| `samples/scripts/tests/language/money-literals.test.kscript` | test | yes, 4 of 4 | yes | same |
| `samples/scripts/tests/language/money-settings.test.kscript` | test | yes, 2 of 2 | yes | gap (A-16, A-69) |
| `samples/scripts/tests/language/native-values.test.kscript` | test | yes, 7 of 7 | yes | same (A-136, R-8) |
| `samples/scripts/tests/language/nested-strings.test.kscript` | test | yes, 7 of 7 | yes | same (A-139) |
| `samples/scripts/tests/language/normalizers.test.kscript` | test | yes, 5 of 5 | yes | same (A-138, R-6) |
| `samples/scripts/tests/language/one-line-fields.test.kscript` | test | yes, 4 of 4 | yes | same (A-62, A-65) |
| `samples/scripts/tests/language/one-line-if.test.kscript` | test | yes, 8 of 8 | yes | same (R-10) |
| `samples/scripts/tests/language/one-of-parameters.test.kscript` | test | yes, 3 of 3 | yes | same |
| `samples/scripts/tests/language/parsed-records.test.kscript` | test | yes, 5 of 5 | yes | same (A-132, A-62) |
| `samples/scripts/tests/language/pattern-groups.test.kscript` | test | yes, 9 of 9 | yes | gap (A-42, A-43, R-6) |
| `samples/scripts/tests/language/pattern-literals.test.kscript` | test | yes, 5 of 5 | yes | same (A-137, R-6) |
| `samples/scripts/tests/language/piped-callbacks.test.kscript` | test | yes, 4 of 4 | yes | same (R-10) |
| `samples/scripts/tests/language/record-methods.test.kscript` | test | yes, 4 of 4 | yes | gap (A-133, A-16, L-1) |
| `samples/scripts/tests/language/records.test.kscript` | test | yes, 7 of 7 | yes | different on purpose (A-62, A-79, A-81) |
| `samples/scripts/tests/language/recursion-and-scope.test.kscript` | test | yes, 5 of 5 | yes | same |
| `samples/scripts/tests/language/refined-string-values.test.kscript` | test | yes, 5 of 5 | yes | same (A-137) |
| `samples/scripts/tests/language/regex-transformations.test.kscript` | test | yes, 5 of 5 | yes | gap (A-11) |
| `samples/scripts/tests/language/reservation-cleanup.test.kscript` | test | yes, 5 of 5 | yes | same |
| `samples/scripts/tests/language/retention-periods.test.kscript` | test | yes, 5 of 5 | yes | gap (A-45, A-71, R-3) |
| `samples/scripts/tests/language/review-scores.test.kscript` | test | yes, 5 of 5 | yes | same (A-134, A-62, R-6) |
| `samples/scripts/tests/language/rule-constants.test.kscript` | test | yes, 5 of 5 | yes | same (A-135) |
| `samples/scripts/tests/language/safe-calls.test.kscript` | test | yes, 4 of 4 | yes | same |
| `samples/scripts/tests/language/safe-markdown.test.kscript` | test | yes, 6 of 6 | yes | gap (A-44) |
| `samples/scripts/tests/language/sets.test.kscript` | test | yes, 18 of 18 | yes | gap (A-10, A-129, A-14, A-16, A-62, A-9, R-10) |
| `samples/scripts/tests/language/signing-keys.test.kscript` | test | yes, 9 of 9 | yes | gap (A-53) |
| `samples/scripts/tests/language/size-limits.test.kscript` | test | yes, 5 of 5 | yes | gap (A-13, A-141) |
| `samples/scripts/tests/language/string-blocks.test.kscript` | test | yes, 5 of 5 | yes | gap (A-143, A-15) |
| `samples/scripts/tests/language/test-checks-and-fakes.test.kscript` | test | yes, 6 of 6 | yes | gap (A-54, A-56, A-57, A-58, A-59) |
| `samples/scripts/tests/language/text-and-collection-helpers.test.kscript` | test | yes, 12 of 12 | yes | gap (A-152, A-153, A-16, A-52, A-55, A-77, R-10) |
| `samples/scripts/tests/language/throw-values.test.kscript` | test | yes, 10 of 10 | yes | different on purpose (A-4) |
| `samples/scripts/tests/language/trailing-commas.test.kscript` | test | yes, 3 of 3 | yes | gap (A-60, B-51) |
| `samples/scripts/tests/language/type-factories.test.kscript` | test | yes, 23 of 23 | yes | gap (A-14, A-150, A-50, A-51, R-10) |
| `samples/scripts/tests/language/type-neighbours.test.kscript` | test | yes, 7 of 7 | yes | same (A-150, A-151) |
| `samples/scripts/tests/language/type-operators.test.kscript` | test | yes, 3 of 3 | yes | same (A-147, R-11) |
| `samples/scripts/tests/language/typed-key-records.test.kscript` | test | yes, 5 of 5 | yes | different on purpose (A-64, A-79) |
| `samples/scripts/tests/language/typed-loops.test.kscript` | test | yes, 14 of 14 | yes | gap (A-141, A-148, A-46, A-73, A-76, R-7) |
| `samples/scripts/tests/language/types/account.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/big-multiplier.kscript` | file | yes | yes | same (A-80, A-83, A-84) |
| `samples/scripts/tests/language/types/block.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/board.kscript` | file | yes | yes | same (L-1) |
| `samples/scripts/tests/language/types/checker.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/directory.kscript` | file | yes | yes | same (A-67) |
| `samples/scripts/tests/language/types/dispatch-policy.kscript` | file | yes | yes | same (A-65, A-67) |
| `samples/scripts/tests/language/types/dispatch-team.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/dispatch-ticket.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/ell.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/entry.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/fork.kscript` | file | yes | yes | same (A-125) |
| `samples/scripts/tests/language/types/gap.kscript` | file | yes | yes | same (A-125) |
| `samples/scripts/tests/language/types/instructions.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/key-batch.kscript` | file | yes | yes | same (A-65) |
| `samples/scripts/tests/language/types/line-values.kscript` | file | yes | yes | same (R-6) |
| `samples/scripts/tests/language/types/login-name.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/mirror.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/move.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/multiplier-entry.kscript` | file | yes | yes | same (A-80, R-6) |
| `samples/scripts/tests/language/types/name-line.kscript` | file | yes | yes | same (A-135, R-6) |
| `samples/scripts/tests/language/types/node-kind.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/node.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/office.kscript` | file | yes | yes | same (A-125) |
| `samples/scripts/tests/language/types/part-number.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/person-name.kscript` | file | yes | yes | same (A-135) |
| `samples/scripts/tests/language/types/plain-shape.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/point.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/prefixed-key.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/quiet-pair.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/review-score.kscript` | file | yes | yes | same (R-6) |
| `samples/scripts/tests/language/types/road.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/rule.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/seat-allocation.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/shirt-size.kscript` | file | yes | yes | same (A-135) |
| `samples/scripts/tests/language/types/shouted.kscript` | file | yes | yes | same (A-80, R-6) |
| `samples/scripts/tests/language/types/staff.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/types/status-reader.kscript` | file | yes | yes | same (A-66) |
| `samples/scripts/tests/language/types/step.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/stripe.kscript` | file | yes | yes | same (A-131) |
| `samples/scripts/tests/language/types/team-address.kscript` | file | yes | yes | same (A-121, R-6) |
| `samples/scripts/tests/language/types/timer-step.kscript` | file | yes | yes | same (A-151, A-80) |
| `samples/scripts/tests/language/types/tree.kscript` | file | yes | yes | same (A-125) |
| `samples/scripts/tests/language/types/triangle.kscript` | file | yes | yes | same (A-125) |
| `samples/scripts/tests/language/types/work-order.kscript` | file | yes | yes | same |
| `samples/scripts/tests/language/value-copies.test.kscript` | test | yes, 31 of 31 | yes | same (A-141, A-144, A-145, A-146, A-149) |
| `samples/scripts/tests/language/variables-and-functions.test.kscript` | test | yes, 8 of 8 | yes | same (A-140, A-141) |
| `samples/scripts/tests/language/variables.test.kscript` | test | yes, 9 of 9 | yes | same (A-142, A-62) |
| `samples/scripts/tests/language/whole-numbers.test.kscript` | test | yes, 5 of 5 | yes | gap (A-47, A-48, A-49, A-78) |
| `samples/scripts/tests/mistakes/argument-kinds.test.kscript` | test | yes, 17 of 17 | yes | gap (B-21, B-60, B-62, B-63, B-69) |
| `samples/scripts/tests/mistakes/convert.test.kscript` | test | yes, 6 of 6 | yes | gap (B-60, B-64, B-65) |
| `samples/scripts/tests/mistakes/csv-values.test.kscript` | test | yes, 12 of 12 | yes | gap (B-60, B-66) |
| `samples/scripts/tests/mistakes/grid-shapes.test.kscript` | test | yes, 3 of 3 | yes | gap (B-60, B-67) |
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
| `samples/scripts/tests/mistakes/sad-path/entry/main-called-at-top.kscript` | file | yes | yes | gap (A-105, B-13, B-15) |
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
| `samples/scripts/tests/mistakes/text-arguments.test.kscript` | test | yes, 7 of 7 | yes | gap (B-60, B-68) |
| `samples/scripts/tests/mistakes/trailing-commas-wrapped.kscript` | file | yes | yes | same (B-52) |
| `samples/scripts/tests/mistakes/trailing-commas.kscript` | file | refuses it, as meant | yes | gap (B-20, B-21, B-7) |
| `samples/scripts/tests/performance/cache.test.kscript` | test | yes, 1 of 1 | yes | gap (B-40, P-1) |
| `samples/scripts/tests/performance/errors/too-big.kscript` | file | yes | yes | same |
| `samples/scripts/tests/performance/graphs.test.kscript` | test | yes, 2 of 2 | yes | different on purpose (B-50, P-1) |
| `samples/scripts/tests/performance/syntax.test.kscript` | test | yes, 16 of 16 | yes | different on purpose (B-30, B-31, B-41, B-42, B-43, B-44, B-45, B-46, B-47, B-48, B-49, B-50, B-53, P-1, R-11, R-14) |
| `samples/scripts/tests/performance/types/box.kscript` | file | yes | yes | same (R-11) |
| `samples/scripts/tests/random-bytes.test.kscript` | test | yes, 1 of 1 | yes | same |
| `samples/scripts/tests/run/setup-handle.test.kscript` | test | yes, 2 of 2 | yes | gap (B-57, B-58, B-59) |
| `samples/scripts/tests/scripts.test.kscript` | test | yes, 6 of 6 | yes | same (B-30, B-33) |
| `samples/scripts/tests/strings.test.kscript` | test | yes, 5 of 5 | yes | same |
| `samples/scripts/tests/types.test.kscript` | test | yes, 2 of 2 | yes | gap (B-34, B-35) |
| `samples/scripts/tour.kscript` | file | yes | no | not yet converted |
| `samples/scripts/types/bookmark.kscript` | file | yes | yes | same |
| `samples/scripts/types/link.kscript` | file | yes | yes | same |
| `samples/scripts/types/medal.kscript` | file | yes | yes | same |
| `samples/scripts/types/owner.kscript` | file | yes | yes | same |
| `samples/scripts/types/repo.kscript` | file | yes | yes | same |
| `samples/scripts/types/visibility.kscript` | file | yes | yes | same |
| `samples/search/catalogue.kscript` | file | yes | no | not yet converted |
| `samples/search/database/migrations/2026_12_10_011517_create_books.kscript` | file | yes | no | not yet converted |
| `samples/search/models/book.kscript` | file | yes | no | not yet converted |
| `samples/search/tests/book.test.kscript` | test | yes, 7 of 7 | no | not yet converted |
| `samples/storage/notes.kscript` | file | yes | yes | different on purpose (C-10, C-11, C-19, C-9) |
| `samples/task-board/_components/finished-count.kscript` | file | yes | no | not yet converted |
| `samples/task-board/_components/task-board.kscript` | file | yes | no | not yet converted |
| `samples/task-board/tests/board.test.kscript` | test | yes, 15 of 15 | no | not yet converted |
| `samples/types/accounts.kscript` | file | yes | no | not yet converted |
| `samples/types/dimensions.kscript` | file | yes | no | not yet converted |
