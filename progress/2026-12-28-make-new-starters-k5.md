# Make, new and starters (parity cluster K5)

28 December, branch `feat/k5-make`.

## Changes

| Rows | Change |
| --- | --- |
| 15-074, 15-156, 15-157, 15-158 | `paths`, `--dir`, folders in names, `--force`, help and questions for each type |
| 15-151, 15-160, 09-115, 08-040, 06-121, 11-013, 12-049, 12-077 | Flags for the built-in kinds, and kinds of a project's own |
| 15-152 | A path alone chooses a route's action |
| 15-155, 15-169, 10-029 | `--add` for libraries; Redis, Valkey and file storage beside a deployment |
| 15-076, 15-167 | Markdown in the assistants' guide; a project from a template folder |
| 15-162, 15-163 | API and full-stack starters with sign-in and owned notes |

15-125 (`kscript publish`) was dropped by decision. Also: an editor can check the pieces of a formatted text block (`kscript/holes`).

In the compiler because `make` is part of the command and reads the project with its parser.

## Checks

`cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- make docs_drift agents:: lsp`. The starter was also made with a catalogue built from kscript-libraries, its four tests run with a local `kscript-services`, and a browser flow done with `curl`: sign up, sign in, add a note; another account does not see it.

## Follow-ups

- MySQL for `make app` (15-163), after its driver.
- In a project with sign-in, `make model --all` does not compile: a strict policy makes every route that takes a user need its guard. Waiting for a decision.
- `make auth` in a project with `kscript/orm` can need `"handlers": true` for it, and does not say so.
- A signed-out page cannot be tried in `test-app`, which has no address of the site.
- Deployments have no domain or backups. `--storage` needs its two keys and TLS or `privateNetwork` set by hand.
- Nothing was run on Windows or macOS.
