# C# samples: search

`samples/search` is converted on kscript/orm and migration: a bookshop model, its catalogue program and the 7 cases. Rows C-98 and C-99 in `tests/samples/gaps/c.json`.

The seventh case refuses a filter on `year` through the type that a filter from data is read into, not through a list on the model.

Checked: the sample runner with 0 files not as recorded, on Linux x64, with KScript 0.25.0 and catalogue 1430.1.

Not checked: Meilisearch, PostgreSQL, Windows and macOS.
