# Moving from C#

These forms look as they did in the C# KScript and mean something else here. Each is on purpose, and for most nothing says so when the program is checked or runs. [The samples](../examples/samples/README.md) record every other difference.

| Row | You wrote | Native does | Write instead |
| --- | --- | --- | --- |
| A-1 | `catch NotFound { return fallback }` with a `null` fallback, to pass the failure on | Recovers with `null`: a handler that returns has handled it | `throw` in the handler |
| A-2 | `"07" in ids`, where `ids` is a `list<any>` of numbers | `false`: text never becomes a number to be compared. `contains`, `indexOf` and `countOf` do the same | `"07"->toInt() in ids` |
| A-3 | `for i in 3..=1` | Nothing: a range goes up | `for i in 3..=1 by -1` |
| A-4 | `return value` in the block of a `match` arm | Leaves the function | End the block with the value |
| A-81 | A field with a default, left out of parsed data or a `map` | Stops with `KS_FIELD`: data is never filled ([records](language.md#literals-take-defaults)) | Give the field in the data, or build the record with a literal |
| A-7 | A relative path of a file, such as `"data.txt"` | Is read from the project or the granted folder, not from the script's folder ([security](security.md)) | The path from there |
| A-9 | Printing or looping over a `set<T>` | The items are sorted, not in the order they were added ([sets](native-types.md#sets)) | A `list<T>` where the order matters |
| A-167 | `==` or `!=` between a `set<T>` and a list | Compares the list as a set, so order and repeats do not count ([native types](native-types.md)). C# never found the two equal | Compare two lists, or `->join()` of each |
| A-11 | `->captures` of a match | Starts with the whole match, so item `n` is group `n` | `->captures->skip(1)` |
| C-43 | A database under `--service local`, to start empty on each run | Keeps what an earlier run stored: C#'s in-memory database forgot between runs, native's does not | Delete what you need gone at the start of the script |
| A-13 | Text longer than 100 million characters | Is made: C# stopped with a Limit error. One value is capped at 2 GB | Give the run `--memory` to hold it lower |
| A-14 | `->type()` of a struct, list, set or union | Gives `map` or `list`, not the name of the type; a union has none | Test the value with `match` |
| A-24 | `i18n.longDuration(1h30m, "en")` | Writes `1 hour, 30 minutes`, with a comma | Nothing: compare against the new text |
| A-44 | A `javascript:` link in Markdown | Stays as its source text, where C# wrote a link to `#` | Nothing: no link is made |
| A-160 | The keys of `crypto.jwk`, written out | Come as `crv`, `kty`, `x`, `y` | Compare the values by key, not the text |
| A-79 | The path of a failed field, such as `err.errors[0].path` | Is `owner.id`, where C# gave `$.owner.id`: a comparison turns false | Compare without `$.` |
| B-52 | `echo` of a list | Prints it in brackets | `->join(', ')` |
| C-5 | A log line, read from the output | Is on standard error | Read `run.errors` in a test |
| C-13 | Markdown marks in a description of `kscript/invoice` | Prints the marks | Write the text without marks |
| C-16 | `'a\nb'` | Keeps `\n` as two characters | `"a\nb"` |
| C-19 | A program that kept files in its folder | Uses another folder name, so what C# kept is not found | Move the files once |
| C-20 | A float that is whole, such as `30.0`, shown to a person | Shows `30.0`, not `30` | Format it with `kscript/i18n` |
| C-21 | A large number in a document table | Is written as it is, `12400` | `i18n.number` of `kscript/i18n` |
| C-33 | A price that is a `float` | Prints `12.0`, not `12` | Money, or format it |
| P-2 | Money, printed | Prints as `GBP12.50` and `-GBP12.50`, without a space | Nothing: compare against the new text |
| C-61 | A client that reads `error` of a refused request | Finds the name of the error there, and the words in `message`: `{"error":"Forbidden","message":"Invite only."}` where C# sent `{"error":"Invite only."}` | Read `message` |
| C-74 | A `PATCH` with a misspelt or unknown field | Drops it without an error, where C# stored it. A wrong type is refused with 422 | Check the names in the client |
| C-53 | A test that visits a missing page or presses a refused button | Gets a reply with its status, where `@visit` threw `NotFound` or `Http` | Assert the status |
| B-76 | `graph.middle(roads)->first()` where several nodes are as central | Gives a list of all of them, so `first()` takes one of them; C# gave its first | Use the whole list |
| C-85 | A client that watches for 429 after too many refused sign-ins | Sees the answer of a wrong password, as before | Limit sign-in in the application, as the sample does |
| C-84 | "Keep me signed in" | Picks 30 days, and signs out after two days without a visit; without it, an hour | Nothing |

## Not there yet

These wait until after the move. The id is the row in the [gap files](../tests/samples/gaps/a.json).

| Row | Today |
| --- | --- |
| A-32 | No trace level, and a test cannot set the level of the log: entries() keeps every level |
| A-33 | combinations(2) of 1,500 items passes the step limit of a test before find looks at it; there is no lazy combinations |
| A-34 | No typed graph: `as graph(of:, edge:, directed)` converts nothing and `->type()` does not name the types; an edge is not filled from its record type |
| A-35 | fromDrawing counts positions in grid places, C# in the characters of the drawing |
| A-36 | A match of `matches` has no kind |
| A-38 | No ->cells() or ->positions_of(), so their errors and messages are not there: reading past a grid is an Index error |
| A-40 | A mask symbol cannot be a function or a regex: MaskError `Expected a scalar cell` |
| A-42 | No read of a group by number or computed name that fails with a message listing the groups: a position past the end is KS_INDEX, a missing name is null |
| A-57 | No matcher for part of a map or of each list item, and no message that names the path |
| A-59 | A test cannot type the answers to a question (KS_ASK) |
| A-84 | A type made from a type with tidy: cannot add a check: (KS_CHECK), so it repeats both rules |
| A-94 | ->numbers() is on text only, not on a list |
| A-98 | A version 7 uuid gives no timestamp: read from its first 48 bits |
| A-107 | bitAnd and bitOr are kscript/collections; no xor, shift or invert |
| A-109 | A duration has no modFloor or divFloor: % and / with code |
| A-120 | A lazy pipeline has no skip, sum, any, find, sort or combinations: ->toList() first |
| A-126 | No ->cells() and no ->positions_of(): helper functions over the rows |
| A-127 | permutations takes no size: take(2) of each and unique |
| A-128 | A mask has one size: no squares or rectangles of any size, and diagonal lines are their own mask |
| A-153 | No variance or mode |
| B-67 | A grid or a text has no `->shapes()`: kscript/mask finds drawn shapes only |
| C-15 | The abstract of a document is plain text: it takes no maths |
| C-24 | `hidden={false}` leaves the space before it: native writes `<ol >` where C# writes `<ol>`. A browser reads both alike |
| C-40 | A job has no `unique_for`, `unique_by`, `retry_on` or `fail_on`, `failed` gets a reason and not the error, and kscript.json names no queues and how long failures are kept. Tries and waits belong to the queue. The receipt is tried 5 times where C# tried it 3 times, as one queue holds both mail jobs, and a worker runs the mail job before the high one |
| C-87 | There is no model update route and no `autosave`: the profile is a form, and the handler reads the account from the session and takes only the bio. The saved bio is always shown. Until then: a profile form with its own handler saves the same fields |
| C-88 | orm.Owned has no `mine()`: every read and write says `ownedBy`, and a changed owner is a ModelError, not Forbidden. Until then: each read and write says `ownedBy`, which works today |
| C-90 | A message after a redirect is written into the page that answers, not flashed to the next one. Until then: the message can stand in the page that answers |
| C-91 | The sample has no passkeys: a test cannot answer for an authenticator. Until then: passkeys work in a site; only a test cannot answer for one |
| C-68 | A socket has no `open:`, `message:` and `close:` handlers of a route: one program takes each event, and finds the route again from a value kept with the socket. Until then: one program takes every socket event |
| C-69 | A message is not read into a type by itself: the program checks it and writes its own 422 answer. Until then: a handler checks the message itself |
| C-72 | A middleware of a socket is a test in the code that opens it. Until then: the code that opens a socket tests what the middleware tested |
| C-67 | There is no `except:` for a message to every socket, and no broadcast or `sockets()`: every socket joins a room of kscript/rooms, which needs the shared store and the service. Until then: a room holds who is to get a message |
| C-64 | An accepted socket of a test has no status, where C# answers 101. Until then: only a test reads the status of an accepted socket |
| C-65 | A socket that is refused carries the status and no body, so `Invite only.` is lost. Until then: the status says that it was refused |
| C-56 | The bearer token of `http.auth.token_env` is not built in: a guard compares it with `crypto.sameSecret`, which needs the service and a token of 16 characters or more. Until then: a guard compares the token |
| C-60 | `use:` takes a guard of its own file, so an imported guard is wrapped in one. Until then: a guard of the same file wraps the imported one |
| C-58 | There is no `log` middleware: a request that succeeds is not logged. Until then: a handler can log what it answers |
| C-51 | A test cannot press a key or change a box that is bound outside a form: it posts the call that the script would post, with `_call`, `_kind` and `_set.<name>`. Until then: a test posts the call that the page would post |
| C-55 | `press` of kscript/test-app takes no `type="button"` button, which a component's own page can have. The buttons are written without a type. Until then: the buttons are written without a type |
| C-52 | A handler names one action of the component, so `toggle:`, `add: to:`, `remove: from:`, `increment:`, `set: to:`, `reset:` and `cycle:` are each written as an action. Until then: an action of a few lines does each |
| A-37 | A graph written with toJson cannot be read back: its fields are private (KS_PRIVATE). Until then: no site reads a graph back from JSON |
| A-117 | No `Type->is(value)`: a typed let with catch; whether one type is another is asked with a value. Until then: a typed `let` with `catch` answers the same |
| B-68 | A `null` symbol of a mask has no word of `any`: it is refused as `Expected a scalar cell`. Until then: the mask names its empty cells another way |
| B-72 | A loop steps with `by`, a list in a `for` gives no position, and a `match` arm has no guard. A sort with a comparator is `sortBy`, and `->round(2)` is `round` of kscript/math. Until then: a loop over positions and an `if` in the arm say the same |
| B-82 | A list has no find, and a caught typed error has no status (A-27): the first of a filter, and the numbers are written into the message. Until then: a filter and `->first()` find the item |
| B-55 | kscript/markdown highlights few tokens, with its own classes (`keyword`, `string`, `number`, `comment`): no functions, types, variables, operators, interpolation or HTML attributes; an unknown language is not refused, and its name is matched by case. Until then: code is highlighted with fewer colours |
| C-46 | No conversion between units of length: a function with the factors. Until then: a function with the factors converts |
