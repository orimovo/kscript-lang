# Moving from C#

These forms look as they did in the C# KScript and mean something else here. Each is on purpose, and for most nothing says so when the program is checked or runs. [The samples](../examples/samples/README.md) record every other difference.

| You wrote | Native does | Write instead |
| --- | --- | --- |
| `catch NotFound { return fallback }` with a `null` fallback, to pass the failure on | Recovers with `null`: a handler that returns has handled it | `throw` in the handler |
| `"07" in ids`, where `ids` is a `list<any>` of numbers | `false`: text never becomes a number to be compared. `contains`, `indexOf` and `countOf` do the same | `"07"->toInt() in ids` |
| `for i in 3..=1` | Nothing: a range goes up | `for i in 3..=1 by -1` |
| `return value` in the block of a `match` arm | Leaves the function | End the block with the value |
| A field with a default, left out of parsed data or a `map` | Stops with `KS_FIELD`: data is never filled ([records](language.md#literals-take-defaults)) | Give the field in the data, or build the record with a literal |
| A relative path of a file, such as `"data.txt"` | Is read from the project or the granted folder, not from the script's folder ([security](security.md)) | The path from there |
| Printing or looping over a `set<T>` | The items are sorted, not in the order they were added ([sets](native-types.md#sets)) | A `list<T>` where the order matters |
| `->captures` of a match | Starts with the whole match, so item `n` is group `n` | `->captures->skip(1)` |

## Not there yet

These wait until after the move. The id is the row in the [gap files](../tests/samples/gaps/a.json).

| Row | Today |
| --- | --- |
| A-7 | A test cannot read a file through kscript/io in the sample run: the package needs a `host` grant that the runner does not give (KS_GRANT), so how native takes a relative path is not observed here |
| A-32 | No trace level, and a test cannot set the level of the log: entries() keeps every level |
| A-33 | combinations(2) of 1,500 items passes the step limit of a test before find looks at it; there is no lazy combinations |
| A-34 | No typed graph: `as graph(of:, edge:, directed)` converts nothing and `->type()` does not name the types; an edge is not filled from its record type |
| A-35 | fromDrawing counts positions in grid places, C# in the characters of the drawing |
| A-36 | A match of `matches` has no kind |
| A-38 | No ->cells() or ->positions_of(), so their errors and messages are not there: reading past a grid is an Index error |
| A-40 | A mask symbol cannot be a function or a regex: MaskError `Expected a scalar cell` |
| A-42 | No read of a group by number or computed name that fails with a message listing the groups: a position past the end is KS_INDEX, a missing name is null |
| A-56 | test.near does not say `within X of Y` |
| A-57 | No matcher for part of a map or of each list item, and no message that names the path |
| A-59 | A test cannot type the answers to a question (KS_ASK) |
| A-84 | A type made from a type with tidy: cannot add a check: (KS_CHECK), so it repeats both rules |
| A-88 | No partition, unique(by:), find(.., last), pick or omit |
| A-89 | No parse_query for the text of a query |
| A-94 | ->numbers() is on text only, not on a list |
| A-96 | No range of dates: a while loop |
| A-97 | A date has no quarter, week, day_of_year, is_weekend, start_of, since or is_same: kscript/calendar and code |
| A-98 | A version 7 uuid gives no timestamp: read from its first 48 bits |
| A-99 | No url type: kscript/url, and a new path is written by joining it with the query and fragment |
| A-107 | bitAnd and bitOr are kscript/collections; no xor, shift or invert |
| A-109 | A duration has no modFloor or divFloor: % and / with code |
| A-110 | A filePath has no folder or segments: text methods |
| A-120 | A lazy pipeline has no skip, sum, any, find, sort or combinations: ->toList() first |
| A-126 | No ->cells() and no ->positions_of(): helper functions over the rows |
| A-127 | permutations takes no size: take(2) of each and unique |
| A-128 | A mask has one size: no squares or rectangles of any size, and diagonal lines are their own mask |
| A-135 | A type rule cannot name a pattern, list or imported const, and a parameter type takes no rules: the values are written in a named type |
| A-136 | No password type with upper and not common: a hidden checked text with a pattern, without the list of common ones |
| A-152 | No count_by, take_while, skip_while, common(least), common(by:), difference(by:) or permutations(n): functions of the test |
| A-153 | No variance or mode |
| B-36 | `pattern:` takes a written regex only, never a const, so a wrong const cannot be told from a right one |
| B-67 | A grid or a text has no `->shapes()`: kscript/mask finds drawn shapes only |
| C-15 | The abstract of a document is plain text: it takes no maths |
| C-24 | `hidden={false}` leaves the space before it: native writes `<ol >` where C# writes `<ol>`. A browser reads both alike |
| C-40 | A job has no `unique_for`, `unique_by`, `retry_on` or `fail_on`, `failed` gets a reason and not the error, and kscript.json names no queues and how long failures are kept. Tries and waits belong to the queue. The receipt is tried 5 times where C# tried it 3 times, as one queue holds both mail jobs, and a worker runs the mail job before the high one |
| C-42 | `kscript worker` needs an entry script, so kscript.json names signup.kscript as `main`, and the package kscript/worker with the service right. The original needs neither. the C# flag that stops an empty worker is `worker once` |
| C-43 | The C# shop keeps its database in memory. With `--service local` it stays, so a second run stops on the unique sku |
| C-44 | A taken unique value is `Validation`, where C# throws `UniqueViolation` |
