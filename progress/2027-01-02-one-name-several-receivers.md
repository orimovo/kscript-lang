# One name for several receiver types

A library can declare `clamp` for `int` and for `float`, or `startOf` for `date` and `datetime`. Each form has `self` first, and the static type of the receiver chooses. The rule is in [the language chapter](../docs/language.md#a-function-of-your-own-as-a-method). Built on the methods of a `type` block.

Not done, and needed before the work is whole:

- Editor: a form of an imported file cannot be renamed here, and `lib.twice(1)`, written with the file's name, goes to no form. Hover and go to definition follow the chosen form, of a method and of a plain call; completion offers the name once; rename is refused for a name with forms.
- A value read from a list of no written type has no known type, so a form cannot be chosen for it. That closes with the item types of a typed list.
- Two forms for `list<int>` and `list<string>` stay a duplicate, as an empty list is of both.

Checks: `forms::`, `language::`, `methods::`, `generics::`, `type_methods`.
