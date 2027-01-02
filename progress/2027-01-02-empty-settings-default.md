# A setting that starts empty

`settings App { rates: map = {} }` passed `check` and then failed with `KS_TYPE` wherever nothing supplied a value, which is when the default is needed. The same held for a list that starts as `[]`. The default was handed to the library as `null`: only a number, a text or a boolean was written into the program.

A setting of type `set<..>` failed the same way with or without a value. The list of field names that a block gets, `App.Field`, kept each field's type, and `set#..` read there as the payload of an enum variant. A set is now filled from a list of `kscript.json`, not from one text of a variable.

Check: `settings::a_default_that_is_a_list_or_a_map_is_used_when_nothing_supplies_one`.
