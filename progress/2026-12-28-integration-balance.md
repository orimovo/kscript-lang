# Linux library compatibility

[Run 52284308063](https://github.com/orimovo/kscript-lang/actions/runs/52284308063)
spent 161 seconds running the default package list, 144 on new projects and
12 on shared state. The fourth package lane takes four checks that together
took 69 seconds. The shared state worker now also runs every project matrix
case. The project worker starts the longest SQLite deployment first. The
remaining service lanes redistribute five scripts from storage and database.
The death suite still checks the full aggregate on its own worker.

Run `python3 -B -m unittest discover -s tools -p test_ecosystem.py` and
`actionlint .github/workflows/compatibility.yml`. The regression checks
project selection with a new matrix case, its failure and a new ordinary
case. Hosted timings still need a full Linux compatibility run.
