# Clusters for the open parity rows

[Parity status](README.md). Made on 27 December from `main` at `5f97ea36`. It changes no row.

An open row is one marked 🔨 Partly or ❌ Missing: 255 rows, 13 of them high priority. The README table is from 26 December and says otherwise. Each open row is in exactly one cluster below.

## Clusters

| Cluster | Name | Rows | High | Repository | Depends on | Needs a decision |
| --- | --- | ---: | ---: | --- | --- | --- |
| K0 | Wave: numbers, database, queue, files (in progress) | 24 | 2 | both | none | No (another thread owns it) |
| K1 | Language, types and check | 44 | 0 | both, mostly lang | K0 | Yes |
| K2 | Editor and formatter | 29 | 0 | lang (libs for the VS Code extension) | formatter rows: K1. Editor rows: none | Yes (formatter rows) |
| K3 | Web: routes, serving, views, styles | 31 | 0 | both | K0 | Yes |
| K4 | Runtime, logs, testing and timing | 35 | 0 | both | K0, K3 (same host and socket files) | Yes |
| K5 | Make, new and starters | 22 | 3 | lang (libs starters) | K0. 15-163 choices for MySQL and sign-in: K7 (09-018), K8 | No |
| K6 | Ship: build, packages, desktop, settings, docs | 24 | 4 | both | K0, K5 (help.rs, main.rs), K1 (modules.rs) | Yes |
| K7 | Data and services | 26 | 2 | mostly libs | K0 | Yes |
| K8 | Sign-in, sessions and identity | 20 | 2 | mostly libs | K7 only for 08-048, 10-027, 09-031 (shared database or Redis) | Yes |
| **Total** | | **255** | **13** | | | |

## Rows and files

The files are where the work is expected to land. They come from the source layout and the row text, not from a design of each row.

### K0 · Wave: numbers, database, queue, files (in progress)

Main files: src/system.rs, src/native.rs, src/service.rs, src/modules.rs, src/main.rs, src/make.rs, src/worker.rs, src/values.rs, src/compiler*.

Rows (24): 03-072, 05-007, 05-014, 05-027, 05-036, 05-040, 05-043, 05-058, 05-071, 10-010, 10-044, 10-047, 10-064, 10-067, 10-081, 10-082, 10-101, 10-102, 11-033, 14-135, 15-062, 15-084, 15-085, 15-127.

High: 10-010, 15-062.

### K1 · Language, types and check

Main files: src/syntax.rs, src/compiler*, src/values.rs, src/vm.rs, src/refinement.rs, src/modules.rs, src/lint.rs, src/codes.tsv; libs graph, collections.

Rows (44): 01-007, 01-021, 01-027, 01-050, 01-055, 01-057, 01-061, 01-070, 01-116, 01-117, 01-123, 01-127, 02-009, 02-010, 02-069, 02-087, 02-089, 02-095, 02-098, 02-102, 02-111, 03-006, 03-020, 03-048, 03-062, 03-074, 03-099, 03-109, 04-005, 04-007, 04-012, 08-037, 14-099, 14-101, 14-108, 14-131, 14-138, 14-139, 14-144, 15-015, 15-105, 17-003, 17-005, 17-007.

### K2 · Editor and formatter

Main files: src/lsp/, src/editor.rs, src/editor/, src/highlight.rs, src/debug.rs, `format` in src/syntax.rs; libs kscript-ide.

Rows (29): 02-108, 02-109, 02-110, 03-107, 07-079, 09-117, 09-118, 12-050, 14-047, 14-060, 14-061, 14-071, 14-073, 14-075, 14-076, 14-077, 14-082, 14-088, 14-094, 14-095, 14-096, 14-097, 14-147, 14-148, 14-150, 15-110, 15-177, 15-178, 15-179.

### K3 · Web: routes, serving, views, styles

Main files: src/sockets.rs, src/views.rs, src/view_html.rs, src/css.rs, listen flags in src/system.rs; libs routes, http, openapi, style, markdown, document, component.

Rows (31): 06-010, 06-011, 06-012, 06-013, 06-014, 06-027, 06-033, 06-068, 06-073, 06-079, 06-080, 06-084, 06-085, 06-086, 06-088, 06-099, 06-118, 06-119, 07-013, 07-042, 07-061, 07-064, 07-075, 07-077, 12-030, 12-076, 15-080, 15-096, 15-123, 15-185, 17-010.

### K4 · Runtime, logs, testing and timing

Main files: src/system.rs, src/runtime.rs, src/process.rs, src/log.rs, src/test_runner*, src/sockets.rs (test client); libs log, io, process, test, mail, ai.

Rows (35): 01-028, 01-053, 01-054, 01-078, 01-097, 01-098, 05-038, 05-039, 05-041, 05-062, 05-063, 05-072, 06-065, 06-074, 09-116, 11-008, 11-021, 11-039, 14-003, 14-009, 14-013, 14-025, 14-037, 14-040, 14-111, 14-112, 14-113, 14-141, 14-143, 15-011, 15-018, 15-065, 15-113, 15-194, 17-008.

### K5 · Make, new and starters

Main files: src/make.rs, src/make/, src/*_starter.rs, src/agents.rs, help text; libs _starter.

Rows (22): 06-121, 08-040, 09-115, 10-029, 11-013, 12-049, 12-077, 15-074, 15-076, 15-125, 15-151, 15-152, 15-155, 15-156, 15-157, 15-158, 15-160, 15-162, 15-163, 15-167, 15-169, 15-193.

High: 15-162, 15-163, 15-169.

### K6 · Ship: build, packages, desktop, settings, docs

Main files: src/app_build.rs, src/backend.rs, src/catalogue.rs, src/install.rs, src/versions.rs, src/lib_*.rs, src/settings.rs, src/docs*.rs, src/modules/publisher; libs desktop, docs.

Rows (24): 05-037, 06-082, 10-095, 13-014, 13-016, 13-062, 13-066, 13-071, 15-058, 15-066, 15-068, 15-082, 15-131, 15-135, 15-143, 15-144, 15-146, 15-176, 15-184, 15-186, 15-187, 15-188, 15-191, 15-196.

High: 13-062, 15-135, 15-143, 15-144.

### K7 · Data and services

Main files: libs orm, sql, database, migration, redis, queue, event, bucket, run, server and deploy targets; services storage, redis, jobs; lang src/compiler/queries.rs, src/service.rs.

Rows (26): 09-007, 09-013, 09-017, 09-018, 09-030, 09-036, 09-045, 09-070, 09-084, 09-099, 09-107, 09-130, 10-025, 10-055, 10-057, 10-099, 15-026, 15-027, 15-031, 15-037, 15-042, 15-045, 15-051, 15-063, 15-117, 15-198.

High: 10-057, 15-045.

### K8 · Sign-in, sessions and identity

Main files: libs auth, oidc, policy, session; services identity, oidc, visits.

Rows (20): 01-100, 06-125, 08-021, 08-035, 08-048, 08-049, 08-063, 08-064, 08-065, 08-066, 08-067, 08-068, 08-075, 08-084, 09-008, 09-031, 10-027, 15-097, 15-098, 15-103.

High: 01-100, 06-125.

## Order

```mermaid
graph TD
    K0[K0 wave, in progress]
    K1[K1 language and check]
    K2[K2 editor and formatter]
    K3[K3 web]
    K4[K4 runtime and testing]
    K5[K5 make and new]
    K6[K6 ship and docs]
    K7[K7 data and services]
    K8[K8 sign-in]
    K0 --> K1
    K0 --> K3
    K0 --> K5
    K0 --> K7
    K3 --> K4
    K1 -->|formatter rows| K2
    K5 --> K6
    K1 --> K6
    K7 -.->|three rows| K8
    K7 -.->|MySQL choice| K5
    K8 -.->|sign-in choice| K5
```

A dotted line holds back only the rows named above, not the whole cluster.

| Step | Start | At the same time because |
| --- | --- | --- |
| Now | K0 (running), K2 editor rows, K8 | The wave branches change nothing in `src/lsp/` and little that sign-in needs |
| After K0 merges | K1, K3, K5, K7 (with K2 and K8 still running) | Separate main files. See the shared files below |
| Then | K4 after K3, K6 after K1 and K5, K2 formatter rows after K1 | They edit the same files as the cluster before |

Do not run these pairs at the same time:

| Pair | Shared |
| --- | --- |
| K1 and K2 formatter rows | `src/syntax.rs` |
| K3 and K4 | `src/system.rs`, `src/sockets.rs` |
| K5 and K6 | `src/help.rs`, `src/main.rs` |

Smaller overlaps to expect: K7 and K8 both build in `services/` of kscript-libraries and both raise the library catalogue. Every cluster edits `plans/parity/`, `docs/` and `src/codes.tsv` or `src/help.rs` here and there, and the README counts will conflict: refresh them at merge time.

Not ticked by K0 but touched by it: 05-037 (the files branch adds named folders, K6) and 09-017 (the database branch extends named databases, K7). Read those rows again after K0.

## Decisions

A builder can take a cluster and leave the gated rows. An answer is needed for these.

| Cluster | Decision | Rows |
| --- | --- | --- |
| K1 | Which host failures become errors that can be caught | 01-050 |
| K1 | `spawn` and `await` before 1.0 | 01-027 |
| K1 | New value kinds: whole numbers of any size, a set type, printing of plain floats | 02-009, 02-010, 03-048, 03-074 |
| K1 | Language additions: operators on own types and library types, a method that changes `this`, values without quotes, generic graphs | 02-095, 02-102, 04-005, 04-012, 17-003 |
| K1 | Text: whole characters, Unicode normalising | 03-006, 03-020 |
| K1 | Behaviour: deeper recursion, fatal limits, readable `echo` of a map, a library method on an untyped value, checking library blocks, a type's schema at run time | 01-007, 01-061, 01-123, 03-109, 04-007, 14-131 |
| K2 | Formatter: wrap long lines, any settings or ignore comments | 02-108, 02-109, 14-094, 14-095, 14-096, 15-110 |
| K2 | Import fixes in the editor | 14-061 |
| K3 | HTTPS while developing | 06-080, 15-080 |
| K3 | Streaming answers: over HTTP or over sockets | 06-119, 07-061 |
| K3 | Own 500 page, leaving out an unsafe value, file pages, component CSS, compiling CSS while serving, choices in stylesheets, OpenAPI from routes, Markdown extras | 06-073, 06-084, 06-086, 06-088, 07-013, 07-064, 07-075, 12-076 |
| K4 | Where `sleep` lives, and which library ships a retry add-on | 01-028, 01-054, 14-143 |
| K4 | Log targets | 01-078, 05-072 |
| K4 | Which cleanup runs on Ctrl+C | 17-008 |
| K4 | Scratch folder, watch, profiling, test database per file or per case | 05-038, 05-041, 09-116, 14-111 |
| K6 | May a build embed files and fix its own grants | 15-144 |
| K6 | May the agents file point at `kscript describe` for doc comments | 15-191 |
| K7 | Is MySQL in scope for 1.0 | 09-018 |
| K7 | Model hooks, shared query type, `orm.Uuid`, a model on a named database | 09-017, 09-030, 09-070, 09-130 |
| K7 | Should the CLI bring or start the provider | 10-057 |
| K7 | Should `kscript run` start containers | 15-027 |
| K8 | Should native be an identity provider | 08-065 to 08-068, 15-103 |
| K8 | May accounts live in the app's database, and be read as a model | 08-021, 09-031 |
| K8 | `before` hook in policy, PostgreSQL identity store, longer sign-in, one session for OpenID Connect and passwords | 08-035, 08-048, 08-063, 08-064 |

## Rows whose text is out of date

Seen while reading the code. Check and update these first: some may need only a test and a tick. No row was changed here.

| Row | Cluster | Found |
| --- | --- | --- |
| 10-055 | K7 | `kscript/event` has `event` blocks, `on:` on a job and a `listeners` folder |
| 01-078, 05-072, 11-021, 15-065 | K4 | `kscript/log` exists, with `--log-level`, `--log-format json` and `log.entries()` in tests. No file or web target was found |
| 01-054, 14-143 | K4 | `kscript/client` has `retry` for HTTP calls. No general add-on was found |
| 06-099 | K3 | `md.highlight` in `kscript/markdown` colours kscript, js, json, sql, sh and python. HTML and CSS are missing |
| 15-193 | K5 | A new project that uses `kscript/mcp` with the `local` label gets `CLAUDE.md` (`starter` in `src/agents.rs`) |
| 01-057 | K1 | The "Still missing" cell is empty |

## What was checked

Count: a script read every table row whose ID has the form `NN-NNN` in the area files, took those whose "Now" cell starts with 🔨 or ❌ (255, no duplicate IDs), and compared that set with the IDs assigned to K0 to K8. Result: 255 assigned, none twice, none missing, none extra. K0 is the set of rows whose "Now" cell turns to ✅ on `feat/wave-numbers`, `-database`, `-queue` or `-files` (24).

| Checked how | What |
| --- | --- |
| Read in code or git | The 24 K0 rows and the files those branches change; the six findings above (kscript-libraries `main` at `7f02594`); IPv4-only listening in `src/system.rs` (17-010); `--target` in `src/main.rs` and `src/app_build.rs` covers musl and app builds (15-143); the formatter is in `src/syntax.rs` |
| Inferred from row text | Everything else: that each row is still open, which files it will touch, its repository, the dependencies, and which decisions are still unanswered. No KScript program was run |
