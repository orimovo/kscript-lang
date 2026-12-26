# Compiler wave: queue and cache

| Row | Change | Test |
| --- | --- | --- |
| 10-055 | Two `event` blocks of one name are `KS_DUPLICATE` at `check` | `tests/worker.rs` |
| 10-010 | `rates->forget()` and `rates->forget("GBP")` clear kept results in this process | `tests/add_on_slots.rs`, `src/slots/tests.rs` |
