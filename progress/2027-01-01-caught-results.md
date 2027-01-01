# A caller can catch every broken result

Rulings of the design owner on A-118, both points of the security review included.

| Before | Now |
| --- | --- |
| Only a `fn` with its result written at a function value could be caught | Every declared result: a direct or method call, a passed function, a callback of a list method, a `let`-held `fn`, a result type from the slot |
| | No `try` inside the function sees its own result check. Uncaught, the same code and place as before |

Turned on purpose: `typed_readers::a_named_function_and_a_type_from_the_slot_are_caught_by_the_caller`. Two tests that count checks count the catchable instruction too. Not here: a wrong field of a record written with a call, which goes with A-70.

