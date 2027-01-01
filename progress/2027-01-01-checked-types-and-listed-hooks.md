# Two faults found by the C# samples

Found while converting `samples/scripts/tests/language`. Rulings: the design owner, A-8 and A-83.

| Fault | Now |
| --- | --- |
| A type over `money` or `duration` kept written text as text: as an argument, a result, a field or an assignment. `+` then glued it on and said nothing | The value is money or a duration. A text variable or a choice of two texts is taken too, as the plain type takes them |
| A declared result that a value broke was fatal inside `try`, except for a `fn` written with its result at a function value | Every declared result is a `Type` failure that the caller can catch (A-118, ruled with language.md in front). Uncaught, the same code as before |
| `tidy:` and `check:` did not know a function that `import "x" { name }` lists | They do |

Tests: `refinements::written_text_becomes_the_value_of_a_type_over_money_or_a_duration` and `type_checks::a_type_can_name_a_listed_import_for_tidy_and_check`, on the VM and as a program.

Turned on purpose: `typed_readers::a_named_function_and_a_type_from_the_slot_are_caught_by_the_caller`. Two tests that count checks now count the catchable instruction too. Not here: a wrong field of a record written with a call, which goes with A-70.
