# Found at the end: old KScript against native

[All areas](README.md). 17 of 23 work.

| ID | Old feature | Now | Priority | Native today | Still missing | Decision needed |
| --- | --- | --- | --- | --- | --- | --- |
| 17-001 | Run a long calculation to its end | ✅ Works |  | A script that a person starts has no step limit. `--steps` and `--deadline` stay as a choice, and Ctrl+C ends it. Test: tests/budgets.rs::only_a_flag_limits_the_steps_of_a_run |  |  |
| 17-002 | A list, map, record, constant or call as a default value | ✅ Works |  | A default is any value the file can build; a parameter's default may call and read the parameters before it, a field's is made of constants. Test: tests/computed_defaults.rs::a_default_is_any_value_the_file_can_build |  |  |
| 17-003 | A method that changes its record and also gives an answer (stack, queue, parser) | 🔨 Partly | medium | c->next() alone on a line updates the var when the method returns the changed record. To get an answer too, return a small record with both parts | this cannot be changed, so let top = stack->pop() needs an extra type and a second line that puts the changed record back. Forgetting that line gives the same item for ever, with no warning. Built-in lists do both in one call | Let a method on a var change this, as the built-in ->pop() does? |
| 17-004 | Warn when a thrown or caught error name is misspelt | ✅ Works | high | `check` warns with `KS_ERROR_NAME` when a thrown or caught name looks like a slip. Test: tests/error_names.rs::a_slip_in_an_error_name_is_a_warning |  |  |
| 17-005 | Warn when an error can escape without a catch | ❌ Missing | medium | @throws is checked against the body (14-105), callers are not told | A call that can throw NotFound at the top level gives no warning, and nothing lists the errors a call can raise |  |
| 17-006 | Warn when two values can never be equal | ✅ Works | medium | `==` and `!=` between types that can never be equal are KS_TYPE Test: tests/match_arms.rs::values_that_are_never_equal_are_refused |  |  |
| 17-007 | Warn about text and comments that do not do what they look like | ✅ Works | medium | `check` warns about a name of the file in braces in single quotes (KS_PLAIN_BRACES) and about `let h = minutes // 60` (KS_COMMENT_DIVIDE). Test: tests/lint.rs | | |
| 17-008 | Run finally when a script is stopped with Ctrl+C, and end with code 130 | ❌ Missing | medium | None: the process ends at once by the signal | finally does not run, so a temporary folder, a lock file or a started program stays behind. The old version printed tidied and ended with 130 | Which cleanup may still run, and for how long? |
| 17-009 | Accept a request whose body length is not known first (chunked), and Expect: 100-continue | ✅ Works |  | `Expect: 100-continue` is answered and a plain `Transfer-Encoding: chunked` is read by the server, up to 1 MiB (docs/security.md, Chunked bodies). Tests: `sockets::tests::heads`, kscript-libraries/tests/http_requests.py |  |  |
| 17-010 | Serve on an IPv6 address | ❌ Missing | low | IPv4 only (kscript help serve). A proxy in front can listen on IPv6 | --listen and --listen-public take IPv4 only, and the refusal says a grant is missing instead of naming IPv6 |  |
| 17-011 | A file in the public folder cannot lead outside it | ✅ Works |  | http.serveFile with --public: links are not followed, dot files are not served, and .. is 404. A link to a file inside the folder is not followed either Test: src/files/tests.rs |  |  |
| 17-012 | A text block that holds ``` by using a longer fence | ✅ Works | medium | A block opened with four backticks may hold three Test: tests/script_text.rs |  |  |
| 17-013 | Open a script saved with a byte order mark or Windows line ends | ✅ Works | medium | A byte order mark and Windows line ends both work Test: tests/script_text.rs |  |  |
| 17-014 | Enum members named and, or, not and for | ✅ Works | low | and, or, not and for are enum members. Elsewhere the message says the word is reserved Test: tests/script_text.rs |  |  |
| 17-015 | A type or enum with more than 256 members | ✅ Works | low | An enum takes 4096 members and a record 256 fields. The message names the limit Test: tests/script_text.rs |  |  |
| 17-016 | A whole program: solve sudoku boards | ✅ Works |  | Ported line by line: same answer and the same number of guesses |  |  |
| 17-017 | Records that hold their own type (trees, linked nodes) | ✅ Works |  | struct Node { value: int, left: Node? = null, right: Node? = null } and a function that calls itself |  |  |
| 17-018 | Pick a function by name from a map and call it | ✅ Works |  | steps[name](4) |  |  |
| 17-019 | Text with quotes and calls nested inside { } | ✅ Works |  | "Hi {names->map(fn(n) => "&lt;{n->upper()}>")->join(", ")}!" |  |  |
| 17-020 | Find a function that may end without giving its value | ✅ Works |  | KS_RETURN before the program runs |  |  |
| 17-021 | Two records with the same content are equal, and unique in a list | ✅ Works |  | ==, in and ->unique() compare the content |  |  |
| 17-022 | Print a large answer | ✅ Works |  | 2 million echoed lines (97 MB) arrive complete |  |  |
| 17-023 | Go to the type of a variable from the editor | ✅ Works |  | textDocument/typeDefinition |  |  |
