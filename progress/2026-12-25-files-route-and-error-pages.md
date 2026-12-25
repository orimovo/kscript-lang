# A files route ends automatic serving, and --locked ends the source page

Third train, from the security reading of 25 December. Both rules were decided by the user that day.

| Finding | Change |
| --- | --- |
| With `--public`, a file behind a guarded `routes.files` route was also served without the guard at `/name` and `/static/name` | A program that names `routes.files`, the type `routes.Files` or `http.serveFile` gets no automatic serving. `modules::index::auto_files` sets the library's `autoFiles()`, which is false as written, so an unsure case serves less |
| `kscript serve --locked` in a terminal showed the error page with source | No page with `--locked`. Production and built programs had none already |

## Choices

| Choice | Why |
| --- | --- |
| The whole program, not one router | Two routers answer the same paths |
| A name counts, used or not, a package's included | The compiler cannot tell which route runs |
| `http.serveFile` counts too | A check of one's own around it has the same hole |

Not covered: a handler that writes the `asset` field of `web.Response` by hand, and `routes.file` below a `--read` folder that lies inside the `--public` folder. Neither names a files route.

## Checks

| Check | Where |
| --- | --- |
| Group, mounted file, another file, listed name, own `Files`, two routers, own `serveFile`; HEAD, Range and odd paths; built programs | `tests/static_files.py` of kscript-libraries. Failed with `/plan.png` 200 before the change |
| What counts as a name | `tests/app_bootstrap.rs` |
| No source page in production, with `--locked` or built | `tests/http_answers.py` of kscript-libraries |

Run on macOS (arm64) only, with a `--features host` release build without LTO.
