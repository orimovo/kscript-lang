# Issue store

Implement `run(commands)`. It takes a list of command strings and returns a list of output lines.

| Command | Effect |
| --- | --- |
| `add:TITLE` | Store an open issue with the next id, starting at 1. Output nothing |
| `close:ID` | Close the issue. Output `missing ID` if there is none |
| `delete:ID` | Remove the issue. Output `missing ID` if there is none. Ids are never reused |
| `list` | One line per issue in id order, `#ID open TITLE` or `#ID closed TITLE` |

Edit only `solution.kscript` or `solution.go`, whichever is present. Do not add files.
