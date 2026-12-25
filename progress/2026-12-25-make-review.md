# Review of kscript make: fields, routes, controllers and models

Rows 15-151 to 15-154, written by the [starters work](2026-12-24-starters.md). The review ran on macOS with SQLite.

## Rules that the review added, each with a test

| Rule | Test |
| --- | --- |
| A lock is refreshed only while every package is still the one in it. Otherwise a person reviews the package and runs `kscript lock` | `make_fields::a_package_that_changed_is_never_locked` |
| The copy of the project in the temporary folder holds only `.kscript` files, `kscript.json` and `kscript.libs.lock` | `a_copy_of_the_project_holds_no_other_files` |
| Ctrl-C removes the copy, and the next command removes what a killed one left | `a_command_that_is_stopped_leaves_no_copy`, `a_copy_that_a_killed_command_left_is_removed_by_the_next` |
| A temporary folder inside the project is not copied | `temporary_files_inside_the_project_are_not_copied_too` |
| Each route for a model with a policy asks it, with any spelling of the method. A policy without that function stops the command | `policies` in `tests/make_files.py` of kscript-libraries |
| `--resource` is refused for a model with a policy, because `resource` asks none | The same |
| The policy of a model is found by its exact name | The same |
| With two `routes` blocks, or none, the error lists the lines to add | `a_file_that_cannot_be_changed_says_which_lines_go_where` |
| A field of a model has a name that a column can have | `a_wrong_word_is_named_and_nothing_is_written` |
| Types of a package beside the application do not count as its own | `a_package_beside_the_application_keeps_its_names` |

The files also say more now: which fields a request may set, that the list asks no policy, and that anyone can send a request that no policy guards.

## What holds

| Tried | Result |
| --- | --- |
| 53 names, fields, paths and flags with `../`, quotes, line breaks, braces, comments, reserved words and other letter cases | None became code, and none left the project |
| 18 route files: comments with braces, one line, tabs, Windows line ends, a byte order mark, other encodings, groups, two blocks | Only the new lines were added, or nothing was written |
| A link in place of 13 files and folders, and `bootstrap` with `../`, an absolute path and `routes/../..` | Nothing was read or written there |
| 17 IDs that are no row, with `GET`, `PUT` and `DELETE` | 400 or 404 |
| `id` and a hidden field in a request, another struct in `create` and `update` | Not set |

## Left open

| What | Detail |
| --- | --- |
| Without `kscript/auth` the policy lets anyone change rows | The old KScript asked for a signed-in user. It is written in the file, the guide and the output. A decision for the owner |
| Text with a zero byte | Answers 500. The database service refuses it, also without `kscript make` |
| `PATCH` | The five routes have no line for it. `resource` has |
| `make config` with fields | Writes a struct, also where `kscript/settings` is there |

What the old command had and this one lacks is in [the table](../plans/parity/cli-projects.md), rows 15-151 and 15-152.

Only read, not run: Windows, Linux and PostgreSQL. CI runs them.
