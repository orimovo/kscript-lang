# Convert the top-level sample scripts

`errors`, `move-files`, `repos`, `tour` and the fourteen native types of `samples/scripts` are converted. Differences: B-70 to B-73, and `repos.kscript` is listed under B-34.

Check: `python3 -B tools/samples.py native --kscript target/release/kscript` reports 0 files not as recorded. `errors`, `tour` and the native types were also run. `repos` stops with `KS_DATE`, as B-34 records. `move-files` is only checked: it asks questions and moves files. `counter.kscript` and `samples/programs` are not converted yet.
