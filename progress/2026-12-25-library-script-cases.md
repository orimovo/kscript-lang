# A library script that names its failed cases is compared by them

| Change | Where |
| --- | --- |
| A failed script that ends with `ecosystem-cases` and a JSON list is compared with main case by case, by file, name and code | `tools/ecosystem.py` |
| Only the last run of a script is read, and a run that names cases never matches one that names none | `tools/ecosystem.py` |
| `tests/library_examples.py` of kscript-libraries writes the line | kscript-libraries, branch `feat/a28-examples-carry-on` |

See [the library tests](../docs/ci-cd.md#the-library-tests-before-a-merge).

## Checks

- `python3 -B -m unittest discover -s tools -p test_ecosystem.py`

Gaps:

- Every other library script is still compared by its first code and exit status.
- Not run against a library that is red on main.
