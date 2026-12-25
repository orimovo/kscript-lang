# A change to documents only runs what reads documents

| Change | Where |
| --- | --- |
| A PR into main of `docs/`, `plans/` and `progress/` alone runs the repository checks and the tests that read documents, on Linux | `.github/workflows/ci.yml`, `tests.yml`, `tools/ci_platforms.py` |
| `ci-ok` accepts the skipped release jobs only when the first job said so | `ci.yml` |
| A test that reads documents must be in the list of the `documents` job | `tools/check.py` |
| `docs/guide.md`, a push to main and a run by hand still run everything | `tools/ci_platforms.py`, `ci.yml` |

See [Documents only](../docs/ci-cd.md#documents-only).

## Checks

- `python3 -B tools/check.py`
- `actionlint .github/workflows/ci.yml .github/workflows/tests.yml`
- [A branch run with `docs` on](https://github.com/orimovo/kscript-lang/actions/runs/51864419299): the `checks` job took 38 s and the `documents` job 130 s, with 144 tests passed.

Gaps:

- The times of a whole `ci.yml` run are not measured.
- The `ci.yml` path runs only on a pull request, so no branch run shows it.
- The check for tests that read documents looks for a path or a page name in the source. A test that finds a chapter some other way is not seen.
