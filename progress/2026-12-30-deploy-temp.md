# A deploy test keeps its aged folder to itself

`every_step_marks_the_private_folder_as_in_use` ages its private folder by an hour, in the temporary folder that all tests share. Every deploy removes private folders there that are older than 20 minutes, so a test beside it could take the folder between the two steps: `KS_COMMAND_EXIT` in run 52804067529. The test now has a temporary folder of its own, as the test of the removal beside it has, named from the system's temporary folder: a `\\?\` path, which the project's own is on Windows, does not resolve `/..` (the first Windows run failed on that). The product is unchanged.

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --test it -- deploy_steps::
```

Run on Linux. With the mark of the folder delayed by 1.5 s for the check, the old test failed 10 of 10 runs beside the other deploy tests, and the new one none of 10.

⚠️ Seen in passing, not changed: the folder is marked between steps only. A single step that runs longer than 20 minutes can lose its private files to another run's removal.
