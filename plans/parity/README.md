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

## Where it stands on 26 December

| Area | Features | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Language](language.md) | 129 | 101 | 18 | 8 | 2 | 3 |
| [Types and values](types-values.md) | 122 | 102 | 13 | 6 | 1 | 1 |
| [Text and lists](text-collections.md) | 109 | 86 | 20 | 3 | 0 | 1 |
| [Graphs and maths](graphs-math.md) | 70 | 64 | 5 | 1 | 0 | 0 |
| [Terminal, files and network](terminal-io-net.md) | 76 | 60 | 12 | 4 | 0 | 0 |
| [Web server and pages](http-web.md) | 134 | 107 | 21 | 6 | 0 | 2 |
| [Components and styles](components-style.md) | 86 | 76 | 3 | 6 | 1 | 0 |
| [Sign-in](auth.md) | 85 | 65 | 15 | 5 | 0 | 0 |
| [Databases and search](data-search.md) | 131 | 113 | 17 | 1 | 0 | 0 |
| [Cache, queues and storage](cache-queue-storage.md) | 103 | 87 | 15 | 1 | 0 | 2 |
| [Mail, AI and MCP](mail-ai-mcp.md) | 56 | 50 | 5 | 0 | 1 | 0 |
| [Documents](documents.md) | 81 | 74 | 5 | 1 | 1 | 0 |
| [Desktop](desktop.md) | 74 | 69 | 4 | 1 | 0 | 1 |
| [Tests, debugging and errors](devtools.md) | 150 | 109 | 26 | 14 | 1 | 1 |
| [Commands and projects](cli-projects.md) | 198 | 125 | 54 | 18 | 1 | 8 |
| [Found at the end](critic.md) | 23 | 16 | 3 | 4 | 0 | 2 |
| **Total** | **1627** | **1304** | **236** | **79** | **8** | **21** |

Done marks count what is on `main` of kscript-lang (up to pull request 431) and of kscript-libraries (up to 229), plus the LaTeX reader of `kscript/document` 0.2.0. The rows ticked on the evening of 26 December also count kscript-lang up to pull request 465 and kscript-libraries up to 269. The text of an open row can be older. What merged after 0.16.0 needs the next release of the compiler and of the libraries.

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
