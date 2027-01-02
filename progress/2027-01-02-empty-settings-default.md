# A setting that starts empty

`settings App { rates: map = {} }` passed `check` and then failed with `KS_TYPE` wherever nothing supplied a value, which is when the default is needed. The same held for a list that starts as `[]`. The default was handed to the library as `null`: only a number, a text or a boolean was written into the program.

Still wrong: a setting of type `set<..>` passes `check` and fails at run with `KS_TYPE`, with or without a value.

Check: `settings::a_default_that_is_a_list_or_a_map_is_used_when_nothing_supplies_one`.
