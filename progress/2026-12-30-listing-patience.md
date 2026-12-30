# A listing's second of patience is also one count of looks

`disk::tests::many_names_that_never_settle_do_not_stop_a_listing` ended with `KS_TIMEOUT` on macOS in the merge queue. The names of one listing share one second for looking again, but each name started its own 100 looks. 20 names that never settle cost about 2,900 looks: 1.0 s on an idle computer, over the 5 s of the call on a busy one. The 100 looks are now for all names of the call together, so once the second is over a later name gets three looks of its own, with no sleep between them. A file that is just being replaced is still listed.

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --bin kscript -- disk::
```

Run on Linux, with 4 processors and 32 busy loops beside it: the listing test failed 3 of 3 times before (6 s) and passed 5 of 5 after (about 1.5 s). `a_name_after_a_spent_patience_gets_three_looks` checks both sides; before the change a later name got 101 looks. As root, `a_replacement_keeps_permissions_and_leaves_nothing_behind` fails with and without the change. Not run: macOS and Windows outside CI.
