# `check` tells two mistakes that only the run found

- B-63: a `fn` block written at a call of a built-in that uses what it gives (`map`, `filter`, `count`, `countOf`, `indexOf`, `split`, `sortBy`, `max`, `min`, and `replace` of a pattern) has to give a value or throw on every path, else `check` refuses it with `KS_RETURN`. A named function or one held in a variable is not judged. Where the receiver has no known type the call may be a method of the program's own, so it is a warning there, and a struct's own `map` is not judged at all.\n- B-69: a truth value, a float, a text or a map given to `union`, `difference` or `intersect`, or an `int` too, is `KS_ARGUMENT`, as at run, wherever it stands. `common` takes a count, and the same types are refused there.

⚠️ **A break, for the release note:** both refuse programs that `check` passed, and the first refuses one that ran: `[..]->map(fn(x) { echo x })`. Write `for x in .. { echo x }`. A sort key or a `map` that gave `null` on some path now says so at `check`.\n\nNot done: the other built-in arguments (rule A2) need the one table of signatures.

Checks: `callback_values::`, `language::`, `methods::`, `lint::`.
