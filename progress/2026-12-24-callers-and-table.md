# Every failure lists its callers, and the table has graphs and maths

| Changed | |
| --- | --- |
| Callers | A division by zero, a missing key or any other failure lists the functions that led to it, as an uncaught `throw` already did. [Rules](../docs/errors.md#uncaught-errors) |
| JSON | `calls` can be on every run-time diagnostic. It is left out when nothing called the code that failed |
| Parity table | 25 rows, from `kscript/graph` 0.2.0, `kscript/math` 0.1.0 and the callers |
| `kscript/graph` | The guide and a test no longer write `graph.Graph` without types, which version 0.2.0 refuses. Leaving the type out works with both versions |

Next, when `catalogue.json` moves to a catalogue with `kscript/graph` 0.2.0: rewrite the limits in [graphs](../docs/graphs.md) and add named values, trees, grids and diagrams.

Test: `tests/script_arguments.rs::every_failure_names_what_called_the_function`. It failed before the change.
