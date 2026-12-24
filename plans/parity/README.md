# Old KScript against native

Every feature of the C# KScript, checked by running it on native KScript 0.16.0. The goal is that native does all of it. The old spelling does not have to come back.

| Now | Meaning |
| --- | --- |
| ✅ Works | Native does it directly |
| ✅ Works, written differently | Native does the same job by its own design |
| 🔨 Partly | Some of it works, or only a way round exists |
| ❌ Missing | Not there |
| ➖ Dropped | Left out on purpose |

A way round does not close a row (decided 24 December). When a library cannot do a feature fully, the compiler or host change it needs comes next.

## Where it stands on 24 December

| Area | Features | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Language](language.md) | 129 | 68 | 47 | 12 | 2 | 15 |
| [Types and values](types-values.md) | 122 | 73 | 35 | 13 | 1 | 11 |
| [Text and lists](text-collections.md) | 109 | 77 | 23 | 9 | 0 | 5 |
| [Graphs and maths](graphs-math.md) | 70 | 32 | 26 | 12 | 0 | 6 |
| [Terminal, files and network](terminal-io-net.md) | 76 | 32 | 35 | 9 | 0 | 9 |
| [Web server and pages](http-web.md) | 134 | 53 | 68 | 13 | 0 | 22 |
| [Components and styles](components-style.md) | 86 | 37 | 27 | 21 | 1 | 5 |
| [Sign-in](auth.md) | 85 | 39 | 32 | 14 | 0 | 18 |
| [Databases and search](data-search.md) | 131 | 53 | 71 | 7 | 0 | 15 |
| [Cache, queues and storage](cache-queue-storage.md) | 103 | 45 | 54 | 4 | 0 | 20 |
| [Mail, AI and MCP](mail-ai-mcp.md) | 56 | 20 | 30 | 5 | 1 | 8 |
| [Documents](documents.md) | 81 | 30 | 43 | 7 | 1 | 7 |
| [Desktop](desktop.md) | 74 | 0 | 43 | 31 | 0 | 25 |
| [Tests, debugging and errors](devtools.md) | 150 | 47 | 68 | 34 | 1 | 23 |
| [Commands and projects](cli-projects.md) | 198 | 63 | 98 | 36 | 1 | 45 |
| [Found at the end](critic.md) | 23 | 9 | 6 | 8 | 0 | 3 |
| **Total** | **1627** | **678** | **706** | **235** | **8** | **237** |

Rows for dates, numbers and money, desktop windows, component looks, defaults in typed literals, files, questions in a terminal, CSV and YAML, sorting and counting records, queues and Markdown already include what merged on 24 December, after 0.16.0. They need the next release of the compiler and of the libraries.

## Keep it true

- The PR that closes a row changes that row: its state, how native does it and the test that proves it. Delete what is no longer missing.
- Refresh the counts above in the same PR.
- A row that cannot be built says why, and which decision it needs.

## How it was checked

- One reviewer listed each area from the old source, documentation and tests, and wrote a small program for each feature.
- A second reviewer tried to prove each result wrong. A last one looked for features nobody had listed and settled rows that disagreed.
- Every program then ran again. All matched their row. On a busy Mac, 127 needed a second run because the first start of the provider program took longer than the host's five seconds.
- Not checked: native Windows and Linux desktops, and real accounts with outside services.

## Bugs found on the way

| Bug | Row |
| --- | --- |
| A capital letter in `view`, `orm` and `policy` names is reported as a naming mistake | |
| An uncaught `throw` does not show its message | 01-052 |
| `kscript fmt` removes blank lines and joins wrapped lines | 14-091 |
| A second script beside `main.kscript` fails with `KS_LOCK_DRIFT`, and the suggested fix breaks the first | 15-006 |
| `kscript test` fails for root test files once `kscript.dev.lock` exists | 15-006 |
| A nested function whose body is an html fence prints its slots as text | |
| A failed `lib add` leaves the package folder behind and does not name the missing package | |
| A misspelt error name passes `check`, and a 404 becomes a 500 | 17-004 |
| `KS_STEP_LIMIT` does not say how to raise the limit | 17-001 |
| A script saved with a byte order mark does not run | 17-013 |
| `kscript serve --listen '[::1]:0'` is refused as a missing grant | 17-010 |
| The first start of a provider can stop a run with `KS_TIMEOUT` | 13-001 |
