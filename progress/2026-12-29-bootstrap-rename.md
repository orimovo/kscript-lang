# Rename in a project with a bootstrap block

- Rename was refused in every project whose main file has `bootstrap { … }`. The check before a rename parsed each file again, which drops the files the block lists. It now loads the program again over the text that is held, and refuses when that names a file the held program did not. Test: `lsp::protocol::a_bootstrap_project_renames_across_its_listed_files`.
- The `KS_IMPORT` reports on opening such a project, noted with it, no longer happen with `kscript make app --fullstack` and catalogue `catalog/1299.2`.
- `--locked` out of last place was already accepted by `run`, `serve`, `build` and `deploy`. `kscript help serve` no longer asks for it last, and `cli::serve_checks_locks_and_grants_before_listening` holds the reported line.

Not checked: completion in such a project, Windows and macOS.
