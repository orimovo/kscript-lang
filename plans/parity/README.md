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

## Where it stands on 25 December

| Area | Features | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Language](language.md) | 129 | 86 | 30 | 11 | 2 | 4 |
| [Types and values](types-values.md) | 122 | 81 | 31 | 9 | 1 | 4 |
| [Text and lists](text-collections.md) | 109 | 84 | 21 | 4 | 0 | 1 |
| [Graphs and maths](graphs-math.md) | 70 | 58 | 8 | 4 | 0 | 0 |
| [Terminal, files and network](terminal-io-net.md) | 76 | 46 | 24 | 6 | 0 | 1 |
| [Web server and pages](http-web.md) | 134 | 65 | 57 | 12 | 0 | 15 |
| [Components and styles](components-style.md) | 86 | 38 | 27 | 20 | 1 | 5 |
| [Sign-in](auth.md) | 85 | 62 | 18 | 5 | 0 | 1 |
| [Databases and search](data-search.md) | 131 | 75 | 50 | 6 | 0 | 2 |
| [Cache, queues and storage](cache-queue-storage.md) | 103 | 70 | 31 | 2 | 0 | 4 |
| [Mail, AI and MCP](mail-ai-mcp.md) | 56 | 49 | 6 | 0 | 1 | 0 |
| [Documents](documents.md) | 81 | 66 | 13 | 1 | 1 | 0 |
| [Desktop](desktop.md) | 74 | 67 | 6 | 1 | 0 | 2 |
| [Tests, debugging and errors](devtools.md) | 150 | 80 | 46 | 23 | 1 | 3 |
| [Commands and projects](cli-projects.md) | 198 | 106 | 68 | 23 | 1 | 13 |
| [Found at the end](critic.md) | 23 | 10 | 6 | 7 | 0 | 2 |
| **Total** | **1627** | **1043** | **442** | **134** | **8** | **57** |

Done marks count what is on `main` of kscript-lang (up to pull request 387) and of kscript-libraries (up to 190), plus the LaTeX reader of `kscript/document` 0.2.0. The text of an open row can be older. What merged after 0.16.0 needs the next release of the compiler and of the libraries.

## Keep it true

- The PR that closes a row changes that row: its state, how native does it and the test that proves it. Delete what is no longer missing.
- Refresh the counts above in the same PR.
- A row that cannot be built says why, and which decision it needs.

## How it was checked

- One reviewer listed each area from the old source, documentation and tests, and wrote a small program for each feature.
- A second reviewer tried to prove each result wrong. A last one looked for features nobody had listed and settled rows that disagreed.
- Every program then ran again. All matched their row. On a busy Mac, 127 needed a second run because the first start of the provider program took longer than the host's five seconds.
- Rows changed on 25 December name the test on `main` that shows them, or the program that was run.
- Not checked: native Windows and Linux desktops, and real accounts with outside services.

## Bugs found on the way

| Bug | Row |
| --- | --- |
| `KS_STEP_LIMIT` does not say how to raise the limit | 17-001 |
| A script saved with a byte order mark does not run | 17-013 |
| `kscript serve --listen '[::1]:0'` is refused as a missing grant | 17-010 |
| The first start of a provider can stop a run with `KS_TIMEOUT` | 13-001 |
