# C# samples: task-board and types/dimensions

`samples/task-board` is converted: 2 components, its test file of 15 cases, and `main.kscript` for the page that C# served from `index.html`. 13 cases do what the original asks. The other 2 are gaps: a button cannot be switched off while a box is empty (C-48), and an action has no `confirm:` (C-49). `samples/types` is converted too, both files. Passwords are checked for length only there: C# also refuses common ones (A-136). Rows C-45 to C-55 in `tests/samples/gaps/c.json`.

Where `press` of kscript/test-app cannot do what the original test does, the test posts what the script of the page posts (C-50, C-51).

Checked: the sample runner and `tools/check.py`, on Linux x64 with catalog/1408.1. The count of finished tasks was clicked three times in Chromium, with two components side by side.

Not checked: Windows and macOS. Drag, drop and double click were not run, and the original tests none of them.
