# Convert the spreadsheet, route planner and library programs

`samples/programs/spreadsheet`, `routes`, `library`, their native cell types, their tests and `samples/scripts/counter.kscript` are converted. Differences: B-74 to B-80.

Two changes to `tools/samples.py`: a program that imports `kscript/database`, `orm` or `sql` is run with `--service local` on fresh data, and on the VM only, since a built program takes no local service. `examples/samples/programs/kscript.json` makes the programs a project of their own, so that the service grant does not reach the other samples.

Found: `database.tables` of a model imported from another file fails with `KS_TYPE` that no catch takes (B-78).

Check: `python3 -B tools/samples.py native --kscript target/release/kscript` reports 0 files not as recorded. `counter.kscript` is only checked.
