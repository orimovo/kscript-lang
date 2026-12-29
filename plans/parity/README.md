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

## Where it stands on 28 December

Do not count by hand: `python3 -B tools/parity_counts.py --write` recounts this table and the area headers from the rows. In a merge, resolve the rows first and then run it; it also replaces a conflict made only of these totals.

| Area | Features | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Language](language.md) | 129 | 126 | 1 | 0 | 2 | 0 |
| [Types and values](types-values.md) | 122 | 121 | 0 | 0 | 1 | 0 |
| [Text and lists](text-collections.md) | 109 | 109 | 0 | 0 | 0 | 0 |
| [Graphs and maths](graphs-math.md) | 70 | 70 | 0 | 0 | 0 | 0 |
| [Terminal, files and network](terminal-io-net.md) | 76 | 70 | 4 | 0 | 2 | 0 |
| [Web server and pages](http-web.md) | 134 | 134 | 0 | 0 | 0 | 0 |
| [Components and styles](components-style.md) | 86 | 85 | 0 | 0 | 1 | 0 |
| [Sign-in](auth.md) | 85 | 81 | 0 | 4 | 0 | 0 |
| [Databases and search](data-search.md) | 131 | 129 | 2 | 0 | 0 | 0 |
| [Cache, queues and storage](cache-queue-storage.md) | 103 | 103 | 0 | 0 | 0 | 0 |
| [Mail, AI and MCP](mail-ai-mcp.md) | 56 | 55 | 0 | 0 | 1 | 0 |
| [Documents](documents.md) | 81 | 80 | 0 | 0 | 1 | 0 |
| [Desktop](desktop.md) | 74 | 69 | 4 | 1 | 0 | 1 |
| [Tests, debugging and errors](devtools.md) | 150 | 147 | 1 | 0 | 2 | 0 |
| [Commands and projects](cli-projects.md) | 198 | 190 | 3 | 1 | 4 | 0 |
| [Found at the end](critic.md) | 23 | 23 | 0 | 0 | 0 | 0 |
| **Total** | **1627** | **1592** | **15** | **6** | **14** | **1** |

Done marks count what is on `main` of kscript-lang (up to pull request 431) and of kscript-libraries (up to 229), plus the LaTeX reader of `kscript/document` 0.2.0. The rows ticked on the evening of 26 December also count kscript-lang up to pull request 467 and kscript-libraries up to 269. The text of an open row can be older. The counts are of the rows as they stand on 28 December. What merged after 0.18.0 needs the next release of the compiler, and a library change may not be in a released catalogue yet. [What the audit of 28 December checked](../../progress/2026-12-28-parity-audit.md).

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
