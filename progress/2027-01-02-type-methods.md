# Methods of a checked type (R-6)

A `type` block may hold `fn` declarations after its rules. They are compiled as the methods of a struct are (`#Type.method`), so a call on a value of the type finds them through the import of the type, and a type made on a type finds its base's.

The editor completes them, and hover, go to definition, references and rename work for them, through an import too. Methods of a `struct` still have no hover, definition or rename: that was so before and is not changed here. Completion after `->` now also lists the methods of an imported struct.

Checks: `cargo test --features ide,testing,host --test it type_methods followed_and_renamed`, in `tests/type_methods.rs` and `tests/lsp.rs`.

Open:

- A value whose type is lost (`any`, an item of a list written in place) does not find the method: a limit until the full rule for the item types of lists. `check` warns with KS_TYPE_LOST, also where a built-in of the name runs in its place, and the KS_METHOD of the run says the same; a built program still says only that the method failed. A struct's method is picked at run time; a checked text carries no type at run time.
- The samples that spell these methods as `self` functions are not yet rewritten.
- A type made on a type with `tidy` still cannot add a `check` (A-84).
