# `lib add` and `lib update` keep Git from changing library copies

Only `lib vendor` wrote `libraries/** -text`. All three commands now write it with one function, for each folder they put a copy in (`libraries/**`, or a folder beside it that a project keeps). In Git the last matching line wins, so the line is added again when a line that names every file, such as `* text=auto eol=lf`, comes after it. A `.gitattributes` that cannot be read or written stops the command before it changes the project's commands or libraries.

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --test it -- library_updates lib_vendor
cargo test --locked --features host,debug,ide,mcp,fast-build --bin kscript -- library_copy
```

Run on Linux. The new test asks `git check-attr` after both orders and after an update of a copy outside `libraries/`, and fails without the change. Not run: Windows outside CI.
