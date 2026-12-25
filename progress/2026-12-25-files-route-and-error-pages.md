# A files route ends automatic serving, and --locked ends the source page

Third train, from the security reading of 25 December. Both rules were decided by the user that day.

| Finding | Change |
| --- | --- |
| With `--public`, a file behind a guarded `routes.files` route was also served without the guard at `/name` and `/static/name` | A program that names `routes.files`, the type `routes.Files` or `http.serveFile` gets no automatic serving. The compiler sets the library's `autoFiles()`, which is false as written, so an unsure case serves less |
| `kscript serve --locked` in a terminal showed the error page with source | No page with `--locked`. Production and built programs had none already |

## Choices

| Choice | Why |
| --- | --- |
| The whole program, not one router | Two routers answer the same paths |
| A name counts, used or not, a package's included | The compiler cannot tell which route runs |
| `http.serveFile` counts too | A check of one's own around it has the same hole |

## Second reading

The first version left two ways to guard a file and still send it openly. Both are closed.

| Way | Now |
| --- | --- |
| A handler or an `after:` that writes the `asset` of `web.Response`, or `routes.handleFiles` in the program | `routes.send` refuses such an answer with 500 while automatic serving is on. `handleFiles` counts as a files route |
| `routes.file`, or any read of the program, in a `--read` folder that shares files with `--public` | The host never serves a file below `--read` by itself |
| A package with a `kscript/http` of its own (by reading) | Whatever sends a file counts, not only the one that kscript/routes uses |

⚠️ `kscript serve --read . --public public` sends no file without a route. Give `--read` a folder of its own.

## Checks

| Check | Where |
| --- | --- |
| Group, mounted file, another file, listed name, own `Files`, two routers, own `serveFile`; HEAD, Range and odd paths; built programs | `tests/static_files.py` of kscript-libraries. Failed with `/plan.png` 200 before the change |
| An answer by hand, and `--read` inside, equal to and around `--public`; VM and built | `check_less` in `tests/static_files.py`. Failed with the earlier library, and with the earlier host |
| What counts as a name | `tests/app_bootstrap.rs` |
| No source page in production, with `--locked` or built | `tests/http_answers.py` of kscript-libraries |

Run on macOS (arm64) only, with release builds without LTO: the VM, built programs and `--native --release`.

## The finished program decides

`Context::auto_files` looks at what each compiled function leads to, and no longer at which names a module exports. kscript/routes is the package that the application itself names, by its place in the graph. In doubt it is off. Three tests in `tests/app_bootstrap.rs` failed before the change: modules of the application, path packages, and other packages with the same exports.

## Joined with main (#362, #366, #374)

The job "libraries / ecosystem" tests the main branch of kscript-libraries. That needs the block rule of #362 since kscript-libraries#173, so the train failed there with `KS_FOLDER` until it had main too.

#374 also gives each Windows binary 8 MiB of stack. Without it `shell::odd_input_is_an_error_and_no_end` overflowed on Windows.
