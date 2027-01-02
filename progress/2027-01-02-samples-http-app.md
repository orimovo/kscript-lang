# C# samples: http-app

`samples/http-app` is converted: the two route files, joined by `bootstrap` in `main.kscript`, and the pages as `view` declarations. Rows C-56 to C-63 and A-65 in `tests/samples/gaps/c.json`.

The original has no test. `tests/api.test.kscript` checks the guard: a write without the token and one with another token are refused, and repeated wrong tokens get 429. The token is made up and `.env.test` gives it to the test.

The sample runner gives kscript/shared the service, and now runs an added file that is a test.

Checked: the sample runner and `tools/check.py`, on Linux x64. Against `kscript serve`: PATCH bodies that are not JSON (400), not a map or of a wrong type (422), ETags of the api GETs, `min_age=12.5` and repeated wrong tokens.

Not checked: Windows and macOS.
