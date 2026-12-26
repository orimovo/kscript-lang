# Found at the end: old KScript against native

[All areas](README.md). 15 of 23 work.

| ID | Old feature | Now | Priority | Native today | Still missing | Decision needed |
| --- | --- | --- | --- | --- | --- | --- |
| 17-001 | Run a long calculation to its end | 🔨 Partly | high | 5 million loop turns finish. kscript run FILE --deadline 60 --steps 4000000000 raises the limit, up to 900 seconds (docs/security.md:195) | A loop of 10 million turns stops after about 3 seconds with KS_STEP_LIMIT, and the message does not name the flags that help. 200 million turns take about 0.3 s in the old version and more than 60 s here. kscript serve and kscript test have no such flags | Should a script you start yourself have a step limit at all, or only the deadline? |
| 17-002 | A list, map, record, constant or call as a default value | 🔨 Partly | high | `[]` and `{}` work as defaults beside numbers, text, true, false, null, durations, money and enum members. Test: tests/empty_defaults.rs::a_struct_starts_with_an_empty_list_and_map | A list with entries, a constructor, a `const` and `today()` are `KS_DEFAULT` | Allow constant expressions only, or any expression worked out at each call? |
| 17-003 | A method that changes its record and also gives an answer (stack, queue, parser) | 🔨 Partly | medium | c->next() alone on a line updates the var when the method returns the changed record. To get an answer too, return a small record with both parts | this cannot be changed, so let top = stack->pop() needs an extra type and a second line that puts the changed record back. Forgetting that line gives the same item for ever, with no warning. Built-in lists do both in one call | Let a method on a var change this, as the built-in ->pop() does? |
| 17-004 | Warn when a thrown or caught error name is misspelt | ✅ Works | high | `check` warns with `KS_ERROR_NAME` when a thrown or caught name looks like a slip. Test: tests/error_names.rs::a_slip_in_an_error_name_is_a_warning |  |  |
| 17-005 | Warn when an error can escape without a catch | ❌ Missing | medium | @throws is checked against the body (14-105), callers are not told | A call that can throw NotFound at the top level gives no warning, and nothing lists the errors a call can raise |  |
| 17-006 | Warn when two values can never be equal | ✅ Works | medium | `==` and `!=` between types that can never be equal are KS_TYPE Test: tests/match_arms.rs::values_that_are_never_equal_are_refused |  |  |
| 17-007 | Warn about text and comments that do not do what they look like | ❌ Missing | medium | None | 'Hi {name}' prints the braces, and minutes // per is minutes because // starts a comment. Both pass check with no warning |  |
| 17-008 | Run finally when a script is stopped with Ctrl+C, and end with code 130 | ❌ Missing | medium | None: the process ends at once by the signal | finally does not run, so a temporary folder, a lock file or a started program stays behind. The old version printed tidied and ended with 130 | Which cleanup may still run, and for how long? |
| 17-009 | Accept a request whose body length is not known first (chunked), and Expect: 100-continue | ❌ Missing | medium | None. A proxy that buffers bodies, such as nginx with its defaults, sends a length | Clients that stream a body get 400, without a log line that says why: some webhooks and upload tools do this, and curl sends Expect for a large body. Nothing is written to the log |  |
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
