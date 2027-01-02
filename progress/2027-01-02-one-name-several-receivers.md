# One name for several receiver types

A library can declare `clamp` for `int` and for `float`, or `startOf` for `date` and `datetime`. Each form has `self` first, and the static type of the receiver chooses. The rule is in [the language chapter](../docs/language.md#a-function-of-your-own-as-a-method). Built on the methods of a `type` block.

Not done, and needed before the work is whole:

- Editor: rename is refused for a name with forms. Hover, go to definition and references follow the chosen form, for a method, a plain call and `lib.twice(1)`; completion offers the name once.
- A value read from a list of no written type has no known type, so a form cannot be chosen for it. That closes with the item types of a typed list.
- Two forms for `list<int>` and `list<string>` stay a duplicate, as an empty list is of both.
- A struct beside an interface it does not meet stays refused: that it does not is not shown from the declarations yet.
- As with one function, a value that may be null and a struct for an interface `self` are passed plainly, `shown(a)`, not with `->`.

Checks: `forms::`, `language::`, `methods::`, `generics::`, `type_methods`.
