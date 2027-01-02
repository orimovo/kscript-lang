# Moving from C#

These forms look as they did in the C# KScript and mean something else here. Each is on purpose, and for most nothing says so when the program is checked or runs. [The table of the samples](../examples/samples/README.md#the-table-of-them-all) records every other difference.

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
