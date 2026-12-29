# Package resolver follow-ups

Area: `kscript lib` and package resolution. Rules are in [packages](../docs/packages.md).

| Change | Regression |
| --- | --- |
| Replies of `lib add` and `lib update` list the commands that came, and every package that comes is held to the names that `lib add` takes | `library_updates::every_command_that_comes_into_a_project_is_told`, `a_bundle_tells_the_commands_of_what_it_brings`, `a_package_that_comes_along_takes_no_name_that_add_refuses` |
| `lib update` checks the new form of every command kept beside the project before it writes them together | `library_updates::a_project_command_that_changes_its_form_stays_and_the_others_move` |
| `lib remove` of a package from GitHub removes its `LICENSE` | `publishers::removing_it_takes_its_licence_too` |
| `lib add` of a package from GitHub takes the project lock | `published::tests::a_project_that_another_command_changes_is_left_alone` |

Each regression for a defect failed before its change.

```sh
cargo test --locked --features ide --test it -- library_updates:: publishers:: library_bundles:: commands::
cargo test --locked --features ide --bin kscript -- published:: modules::commands::
```

Not run: Windows and macOS. `disk::tests::a_replacement_keeps_permissions_and_leaves_nothing_behind` fails here because the container runs as root.
