# `check` tells two mistakes that only the run found

- B-63: a `fn` block that never returns a value, given to `map`, `sortBy`, `max` or `min`, is a warning (`KS_RETURN`). It is not an error: released `kscript/graph` and `kscript/migration` use `map` for what such a block does, and an error refused them.
- B-69: a truth value, a float, a text or a map given to `union`, `difference` or `intersect`, or an `int` too, is `KS_ARGUMENT`, as at run, wherever it stands. `common` takes a count, and the same types are refused there.

⚠️ The second refuses programs that `check` passed and that fail only if the line runs. That goes in the release note.

Not done: the other built-in arguments (rule A2) need the one table of signatures.

Checks: `callback_values::`, `language::`, `methods::`, `lint::`.
