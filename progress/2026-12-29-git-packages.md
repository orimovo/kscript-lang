# Packages from git repositories

Area: `kscript lib`, package resolution. Rule and design: [a package from git](../docs/packages.md#a-package-from-git).

`lib add` takes a package from any `https` or `ssh` git repository, by address or, after `lib repo add`, by name, with everything it needs or nothing. `lib update` moves or restores such lines. The GitHub shorthand `owner/repository@VERSION` is gone: give the address. Lines made by it still work.

| Case | Regression |
| --- | --- |
| Newest stable tag, series, candidate, no branch | `git_packages::an_address_without_a_version_takes_the_newest_stable_tag` |
| Several packages in a repository | `git_packages::a_repository_with_several_packages_names_each_by_its_folder` |
| The graph, and what refuses it | `git_packages::what_a_package_needs_comes_with_it_or_nothing_does`, `a_graph_that_does_not_fit_changes_nothing` |
| Repository list and names | `git_packages::a_listed_repository_is_reached_by_the_names_of_its_packages` |
| Update, restore, rights, remove | `git_packages::an_update_moves_a_line_without_rights_and_restores_a_folder` |
| How git and ssh are run, and for how long | `git_packages::ssh_asks_nothing_and_lends_nothing_also_with_a_command_of_your_own`, `a_server_cannot_send_git_on_to_another`, `git::tests` |
| Only servers that the person named are contacted | `git_packages::a_server_that_you_did_not_name_hears_nothing`, `a_package_cannot_send_you_to_a_server_you_did_not_name` |
| A typed address is remembered after success only | `git_packages::an_address_that_you_type_is_remembered_once_the_add_succeeds` |
| github.com alone is allowed from the start | `published::tests::only_github_itself_is_allowed_without_being_named`, `git_packages::github_is_asked_without_being_named_and_nobody_like_it` |
| A sign-in helper can ask on the terminal | `git_packages::a_helper_that_asks_on_the_terminal_is_answered` |
| Time limit and interrupt leave nothing running | `git::tests::a_server_that_never_answers_is_left_when_the_time_is_up`, `git_packages::an_interrupted_command_leaves_no_git_and_no_folder` |
| Moved tag, links, addresses | `git_packages::a_tag_that_moved_and_a_link_in_a_package_are_refused`, `git::tests` |

```sh
cargo test --locked --features host,ide --test it -- git_packages:: publishers:: library_updates::
```

Not run: Windows and macOS, a real `https` server, and `ssh` itself (the tests stand in for it).

Gaps: the unit tests of the former GitHub download are replaced by the cases above. The 64 MiB limit is checked while git runs and has no test. Ctrl+C and the ending of a process group on Windows have no test. On Unix git stays in the group of the command and its programs are ended by their parents, so one that leaves its parent first is not found.
