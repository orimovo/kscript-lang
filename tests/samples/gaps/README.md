# The differences from the C# samples

Each `*.json` file here lists differences, and `python3 -B tools/samples.py inventory` reads them all as one list.

**A change adds its rows in a file of its own,** named after the change, and does not append them to another change's file: two open pull requests that write to one file conflict with each other.

- A row is defined once, with `id`, `kind`, `what`, `decision` and `files`. Another file adds files to it with `{"id", "files"}` alone.
- Take a row number that no open pull request uses: the same number defined twice fails the check.
- A change that closes or changes a row edits it where it is defined.
- A decision that cites `plans/sample-decisions.md` names a line: add new lines at the end of that page, so that no other citation moves.
