# New projects, generators and `kscript -r` (group N4, A19 and A20)

## Changed

| Row | Change | Check |
| --- | --- | --- |
| 15-164 | `kscript make app .` takes a folder that holds `.git`, and names the project from the folder | `--test it make::` |
| 15-056 | A refused `name` says that it needs a namespace and shows one | `--test it make::` |
| 15-166 | New projects get a `Makefile`, `.vscode/extensions.json` and `CLAUDE.md` | `--test it make:: issues_starter::` |
| 07-014, 06-105 | `make component`, `page`, `layout`, `view` and `partial` write typed views; `make component --for terminal\|document` | `--test it make::` |
| 15-008, 05-068 | `kscript -r 'CODE' [WORDS]` and `kscript run -r` | `--test it shell::` |
| none | `--locked` counts wherever it stands for `run`, `serve`, `build` and `deploy` | `--test it cli::` |

## Behaviour changes

- The generated component, page, layout, view and partial need `kscript/view`, `html` and `component`. `make` names the missing ones.
- A new project has three more files. An existing project is not touched.

## Not done

- A grant on a program that calls no host gives `KS_USAGE` without saying which flag. This was so before.
