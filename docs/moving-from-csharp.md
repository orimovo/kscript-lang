# Moving from C#

These forms look as they did in the C# KScript and mean something else here. Nothing says so when the program is checked or runs, and each is on purpose. [The samples](../plans/samples.md) record every other difference.

| You wrote | Native does | Write instead |
| --- | --- | --- |
| `catch NotFound { return fallback }` with a `null` fallback, to pass the failure on | Recovers with `null`: a handler that returns has handled it | `throw` in the handler |
| `"07" in ids`, where `ids` is a `list<any>` of numbers | `false`: text never becomes a number to be compared. `contains`, `indexOf` and `countOf` do the same | `"07"->toInt() in ids` |
| `for i in 3..=1` | Nothing: a range goes up | `for i in 3..=1 by -1` |
| `return value` in the block of a `match` arm | Leaves the function | End the block with the value |
| A relative path of a file, such as `"data.txt"` | Is read from the project or the granted folder, not from the script's folder ([security](security.md)) | The path from there |
| Printing or looping over a `set<T>` | The items are sorted, not in the order they were added ([sets](native-types.md#sets)) | A `list<T>` where the order matters |
| `->captures` of a match | Starts with the whole match, so item `n` is group `n` | `->captures->skip(1)` |
