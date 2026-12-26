# KScript writes only its own library folders

## Rule

A command that puts a library in place writes where nothing is, or over the copy that the project's pin records byte for byte. Anything else stays, the command names the folder and changes nothing.

| Command | What stands there is kept | Test |
| --- | --- | --- |
| `lib update` | new library, folder or file of yours, also one that your own declaration names | `library_updates::an_update_keeps_a_folder_of_your_own_where_a_new_library_goes` |
| `lib update` | edited library with a newer release: nothing moves | `library_updates::an_update_keeps_an_edited_library_and_moves_nothing_else_with_it` |
| `lib update`, with names, `--anyway`, `--dry-run` | a repository, a file or a link of yours | `library_updates::an_update_keeps_a_repository_of_your_own`, `..._a_file_of_your_own`, `..._a_link_of_your_own` |
| `lib add` | the library and what it brings | `library_updates::an_add_keeps_a_folder_of_your_own_where_a_library_goes` |
| next command after a cut-short change | what came to stand there since | `library_updates::a_cut_short_change_keeps_a_folder_of_your_own` |
| `make` with `--add` | the libraries that the new files import | `library_updates::make_keeps_a_folder_of_your_own_where_a_library_goes` |
| `make auth` | the sign-in libraries | `make_auth::a_folder_of_your_own_where_a_library_goes_is_kept` |
| `make app` | a folder that holds anything | `make::a_desktop_app_starts_with_its_name` |

The check is in `Change` (`src/lib_change.rs`): when a package is staged, again for all before the first folder moves, and once more at each move.

## Behaviour change

`lib update` used to keep an edited library and move the others. With a newer release for the edited one, it now moves nothing.

## Checks

| Command | Result |
| --- | --- |
| `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- make:: make_auth:: make_fields:: library_ package projects:: catalogue:: shell::` | 312 passed (macOS arm64) |
