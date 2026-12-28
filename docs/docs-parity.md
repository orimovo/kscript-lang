# `kscript docs` parity with the C# docs

F18 replaces `KScript.Docs` from the [C# repository](https://github.com/orimovo/kscript) (read-only reference). Every capability has a row below, and each row ends in one of these states:

| Status | Meaning |
| --- | --- |
| ✅ done | Implemented and covered by a test |
| 🔜 planned | Part of F18, not yet implemented |
| ⛔ gap | Not implemented. The row gives the reason |
| ➖ n/a | C#-only. The Rust language has no equivalent |
| ❓ decision | Waiting on the user |

"Where" names the layer: **core** is `src/docs.rs` in the dev CLI (behind the `docs` feature, absent from production), **library** is `kscript/docs` in kscript-libraries, and **site** is this repository's `site/` folder.

## Command and flags

C# source: `DocsCommand.cs` and `CliReference.cs:246-269`.

| C# flag | Effect | Where | Status |
| --- | --- | --- | --- |
| (none) | Serve on 127.0.0.1:4180 | core | ✅ done |
| `--port N`, `-p N` | Serve on port N | core | ✅ done |
| `[search words]` | Open `/?q=words`; with `--print`, print the matching page | core + library | ⛔ gap. Search is in the page. Words on the command line are a follow-up |
| `--print`, `--no-print` | Print Markdown to stdout. Default when piped | core + library | ✅ `--print [chapter\|kscript/NAME]`, plain text, control characters removed. `--quickstart` is the compact page |
| `--open`, `--no-open` | Launch a browser | core | ⛔ gap. Print the address instead; a launcher flag is a follow-up |
| `--export-to DIR` | Static site | core | ✅ `--export DIR` and `--export-to DIR` |
| `--published` | Hide playground, edit links and build notes | library | ✅ done. Hides edit links and the Playground entry |
| `--hide LIST` | Hide pages, groups, entries, edit links | library | ✅ done. Names a page, a folder of pages, `playground` or `edit-links`. An entry that matches nothing fails |
| `--config FILE` | `published`, `hide`, `pages`, `before`, `after`, `files`, `versions`, `stylesheet`, `syntax` | core reads, library applies | ✅ `published`, `hide`, `versions`, `stylesheet`, `files`, `pages` (route to an HTML file that adds or replaces it), `before` and `after` (HTML files at the start and end of each body). Paths are from the config's folder. Unknown keys fail. ⛔ gap: `syntax` (no XML) |
| `--versions URL` | Version picker JSON | library | ✅ done. `https:` or a local path |
| `--stylesheet URL` | Extra stylesheet link | library | ✅ done. `https:` or a local path |
| `--syntax kscript\|xml` | Example format | — | ➖ n/a. No XML dialect ([AGENTS.md](../AGENTS.md)) |
| `--project` | Write `.kscript/docs/project.md` | core | ✅ done. Also the page `/project/` while serving |
| `--translate`, `--locales`, `--langs`, `--missing`, `--import`, `--prune`, `--check` | Translated copies | — | ⛔ gap. Follow-up (decided 17 December) |
| `-h`, `--help` | Usage | core | ✅ done |
| Global flags | `--env`, `--ansi`, … | core | ✅ shared CLI handling. `--env prod` refuses docs |
| Running-server reuse | Probe `/api/about`, reuse a matching server | core | ⛔ gap. A port clash reports `KS_DOCS_PORT`; reuse needs a probe endpoint and saves little |
| Old temp-site cleanup | Delete stale temp folders | — | ➖ n/a. Rust serves from memory, no temp folder |
| `serve --with-docs`, `--docs-port` | Docs beside a project server | core | ✅ done |

## Deploy prerequisites for the website host

There is no host configuration in this repository yet (deploy is not built), so these are requirements for whoever writes it:

| Prerequisite | Why |
| --- | --- |
| Redirect `/download`, `/releases`, `/benchmarks` (and `/fr/download` and so on) to the same path with a trailing slash, with a 301 | The static site writes `/download/index.html`; the old site answered both forms, so old links must keep working |
| Serve `/<lang>/…` from the translated site trees (`target/i18n/site/<lang>/`) and `/docs/<lang>/…` from the translated docs | The language menu links to both |
| Serve `/404.html` for unknown paths | The site builds it |

## What the docs comparison gates (decided 17 December)

The documentation keeps its own structure: the chapters and library pages, generated for each binary version. The 554 C# guide pages are not ported, and no URL parity or redirect map is required. [site_diff.mjs](../tools/site_diff.mjs) therefore reports route counts and the routes only the old site has as information, not failures (`--strict-routes` makes them fail, for the home, download, releases and benchmarks pages, which must keep their routes and design).

| Gate | Check |
| --- | --- |
| Chrome and design on equivalent pages (header, sidebar, theme, typography, menu, code blocks) | `site_diff.mjs --top` and screenshots of pages with equivalent content, such as `/reference/environment/` |
| Content coverage | Every native language feature and library has a page. The [drift test](../tests/docs_drift.rs) and the library pages cover this; a feature without a page is a gap |

## Site content

C# sources: `DocsSite*.cs`, `Html.cs`, `MethodGuides.cs`, `ErrorExamples.cs`.

| C# capability | C# file | Rust equivalent | Where | Status |
| --- | --- | --- | --- | --- |
| Guide chapters from embedded Markdown | DocsSite.cs | `docs/*.md` and the README embedded in the dev CLI | core | ✅ done. `include_str!`, in the dev CLI only |
| Guide topic sub-pages per `##` | DocsSite.cs:362 | Anchors on the chapter page | library | ⛔ gap. The website uses anchors, not sub-pages, and its URLs win |
| Contents page `/guide` | DocsSite.Contents.cs | `/docs/` index | library | ✅ `/docs/` is the overview |
| Home page with hero and cards | DocsSite.Pages.cs | Website home page | site + library | ✅ site: `site/main.kscript` |
| 404 page | DocsSite.Pages.cs | `404.html`, served with status 404 | library + core | ✅ site: `404.html`. The host serves it with status 404 |
| Layout: header, search, sidebar, prev/next, edit link, "On this page" | DocsSite.Pages.cs | Same | library | ✅ done |
| Header, sidebar and page base styles | docs.css | `site/assets/docs-base.css` (the original file, loaded before the theme), version pill in `native.css` | site | ✅ done. The library's own stylesheet stays first, so a page without the site assets still works |
| Theme toggle | docs.js | Same | library | ⛔ gap. The page follows the system colour scheme, as the old site did |
| Version picker | docs.js, `--versions` | Same | library | ✅ done. Reads `versions.json` |
| Copy button on code | docs.js | Same | library | ✅ done |
| TOC highlight on scroll | docs.js | Same | library | ✅ done |
| Syntax highlighting | docs.js | Same, for `.kscript` | library | ✅ Server-side at render time with the editor's TextMate grammar (`highlight.rs`). No script and no second keyword list. Drift: `generate.py --check` and `kscript_blocks_are_coloured_from_the_editor_grammar` |
| Search index | DocsSite.cs:448 | `search.json` (served) and `search.js` (export) | library | ✅ pages, headings, libraries, functions, errors, commands and methods |
| Markdown rendering | Markdig | Library renderer | library | ✅ headings, tables with alignment, lists, quotes, fences of any length |
| Raw HTML in Markdown | Markdig passes it through | Escaped | library | ✅ stricter by design |
| Link rewriting `.md` → page | DocsSite.cs | Same | library | ✅ done. The site builder fails on a broken link or fragment |
| CLI reference `/cli` | DocsSite.Pages.cs | `COMMANDS` in `main.rs` and `help::topic` | core data + library | ✅ `/reference/cli/`, from `COMMANDS` and the help text |
| `kscript make` templates `/cli/make` | DocsSite.Make.cs | From the CLI's `make` help | core data + library | ⛔ gap. `make` usage is on the commands page. Per-template pages are a follow-up |
| Package reference `/reference/<pkg>` | DocsSite.Reference.cs | Library pages from `describe` | core + library | ✅ done (signatures, docs, examples, grants) |
| Method pages `/reference/methods/<type>` | DocsSite.Reference.cs | `describe` methods and properties (`domain::methods`, `values::FIELDS`) | core + library | ✅ `/reference/methods/<type>/` |
| Variables `/reference/variables` | DocsSite.Reference.cs | — | — | ➖ n/a. No built-in variables |
| Types `/reference/types` | DocsSite.Builtins.cs | `describe` types and native types (`values::TYPES`) | core + library | ✅ `/reference/types/`, plus `/reference/calls/` |
| Errors `/reference/errors` | DocsSite.Builtins.cs | Error-code table, checked against every `KS_*` in `src/` | core + library | ✅ `/reference/errors/`. Test: every `KS_*` in `src/` |
| Settings `/reference/settings` | DocsSite.Builtins.cs | The manifest field list used by `Package::validate` | core + library | ✅ `/reference/settings/`. Test: the manifest validator |
| A to Z `/reference/index` | DocsSite.Builtins.cs | Same | library | ⛔ gap. Search covers it |
| Models `/reference/models` | DocsSite.Models.cs | Covered by library pages | library | ➖ n/a |
| Editor page `/reference/editor` | DocsSite.Editor.cs | Editor chapter | core | ✅ via chapters |
| Directives `/reference/directives` | DocsSite.Directives.cs | — | — | ➖ n/a. XML markup only |
| Environment `/reference/environment` | DocsSite.Environment.cs | Environment table, checked against every `KSCRIPT_*` in `src/` | core + library | ✅ `/reference/environment/`. Test: every `KSCRIPT_*` in `src/` |
| Method guides | MethodGuides.cs | Doc comments in libraries | library | ✅ done |
| Error examples | ErrorExamples.cs | — | — | ⛔ gap. Used only by C# MCP popups |
| Project page `/project` | DocsSite.Project.cs, ProjectGuide.cs | — | — | ⛔ gap. Follow-up (decided 17 December) |
| Project Markdown | ProjectDocsOutput.cs | — | — | ⛔ gap. Follow-up (decided 17 December) |
| Agent docs folder `.kscript/agents/docs` | KScriptDocsFolder.cs | `kscript docs --print` and `kscript mcp` | core | ⛔ gap. Agents read live docs, so no copied folder |
| Editor popup API | EditorDocs.cs | LSP hover from the same semantic model | core | ✅ existing LSP |
| XML ⇄ .kscript conversion | Playground.cs | — | — | ➖ n/a. No XML dialect |
| Assets `docs.css`, `docs.js`, `favicon.svg` | Assets/ | Library CSS and JS. Website art via `files` | library + site | ✅ the site adds its stylesheets, favicon and fonts through `--config` `files` |
| Export: `.html` per page, relative links | DocsSite.Export.cs | Directory indexes, relative links | core + library | ✅ done |
| Export: placeholder for runnable examples | DocsSite.Export.cs | Examples shown as code | library | ✅ done |
| Translated site | Translation/ | — | — | ⛔ gap. Follow-up (decided 17 December) |

## Code execution

| C# capability | C# file | Rust plan | Status |
| --- | --- | --- | --- |
| `/playground` page | DocsSite.Pages.cs | Served mode only. Export shows a notice, as in C# | ⛔ gap. Deferred to a follow-up (decided 17 December) |
| `POST /api/run` | DocsCommand.cs:631, Playground.cs | Compile in memory, run on the VM with no grants, captured output | ⛔ gap. Deferred to a follow-up (decided 17 December) |
| `POST /api/convert` | DocsCommand.cs:651 | — | ➖ n/a. No XML dialect |
| `GET /api/about` | DocsCommand.cs:636 | — | ⛔ gap. Only for server reuse |
| Try-it boxes on guide examples | Html.cs `Try` | Same, served mode only | ⛔ gap. Deferred to a follow-up (decided 17 December) |
| MCP `run_code` | Mcp/DocsTools.cs | `kscript mcp`, a process of its own without grants | ✅ done, with less than the old one ([below](#mcp)) |

## MCP

C# `kscript mcp` tools `search_docs`, `read_doc`, `lookup`, `list_make_commands`, `check_code`, `format_code`, `convert_code` and `run_code`. The Rust [`kscript mcp`](mcp.md) has the same tools, except that there is no XML to convert.

| C# tool | Rust | Status |
| --- | --- | --- |
| `search_docs`, `read_doc`, `lookup` | Over the chapters and `describe` of every installed library | ✅ done |
| `check_code`, `format_code` | A worker process with the project's settings | ✅ done |
| `list_make_commands` | The templates of `kscript make` | ✅ done |
| `convert_code` | — | ➖ n/a |
| `run_code` | A process without grants, with 5 seconds and 64 MB. | ✅ a script without grants. ⛔ gap: answers for prompts, a folder to write in and a database in memory, which the old sandbox had |

## Self-updating docs

The site regenerates from code. Nothing generated is committed, and no docs edit is needed after a language change or a release.

### Sources

| Content | Source of truth | How it reaches the site |
| --- | --- | --- |
| Library reference | Pinned catalogue through `describe kscript/NAME` | `site.libraries`: all of them for the index, the search and the quickstart, its own for a library page, none for a guide page |
| Built-in types, properties, methods, native types | `values::TYPES`, `values::FIELDS`, `domain::methods()` via `frontend::catalog()` (the existing `kscript describe`) | `site.reference.language` |
| Error codes | `"KS_*"` string literals in `src/`, collected by `build.rs` | `site.reference.errors` |
| CLI commands | `COMMANDS` and `help::topic` | `site.reference.commands` |
| Settings | `SETTINGS` in `docs_guide.rs`, checked against the fields `Package::validate` accepts | `site.reference.settings` |
| Environment variables | `ENVIRONMENT` in `docs_guide.rs`, checked against every `"KSCRIPT_*"` literal | `site.reference.environment` |
| Guide prose | `docs/*.md` and `README.md`, embedded in the dev CLI with `include_str!` behind `docs` | `site.chapters` |

`kscript docs --reference` prints the reference data as JSON for CI and agents. `src/command_registry.rs` is project command discovery, not the CLI command list, so the CLI list comes from `main.rs`.

Embedding the chapters replaces the catalogue `assets` field and `tools/docs_guide.py`. The guide then ships with the CLI version it describes, and the manifest change leaves production code.

### Drift checks (`tests/docs_drift.rs`, quick CI job)

| Check | Fails when |
| --- | --- |
| Error table | A `"KS_*"` literal in `src/` has no row, or a row has no literal |
| Environment table | Same, for `KSCRIPT_*` |
| Prose names | A published chapter names a `KS_*` code, `kscript <command>` or `--flag` that the reference data does not contain. Planned or feature-gated names are listed in the test |
| Code blocks | A ` ```kscript ` block fails `kscript check`. ` ```kscript error ` must fail; ` ```kscript next ` waits for a newer library; ` ```kscript fragment ` is not checked, and the fragment count may only fall (43 today) |
| Library pages | An exported page signature differs from `describe` (`library_pages_match_describe`, mandatory once the catalogue includes `kscript/docs`) |
| Links | The site builder finds a broken relative link or fragment |

Design records (`roadmap`, `docs-parity`) and sections headed Planned, Removed or Retired are exempt from the prose-name check. They describe what does not exist yet or no longer exists.

### Pipeline (`docs.yml`)

| Trigger | Builds | Publishes |
| --- | --- | --- |
| Pull request, merge group | The site, with its tests and link check. The drift tests run in `ci.yml` | Nothing |
| Push to main | Latest site at `/docs/` | An artifact |
| Release tag `vX.Y.Z` | Latest site plus a frozen `/docs/X.Y.Z/` and `versions.json` | An artifact |
| `DOCS_DEPLOY` variable is `staging` or `true` | deploys on a push | ✅ job with a staging and a production target, [off until set up](../site/README.md#package-and-host). Never run against a server |

Each release set uses that tag's CLI and pinned catalogue. The version picker reads `versions.json`, carried forward from the last pushed artifact. An archived copy lists only the versions that existed when it was built. The build is skipped, with a notice, while the pinned catalogue has no `kscript/docs`.

## Acceptance

| # | Criterion | Status |
| --- | --- | --- |
| 1 | Every installed library is listed and page signatures match `describe` | ✅ test. It skips until the pinned catalogue has `kscript/docs` |
| 2 | Works fully offline | ✅ |
| 3 | Production archive and build have no docs command | ✅ test |
| 4 | `site/` builds with `kscript docs --export` | ✅ `tools/docs_site.py` now only adds the home page, shared files and link checks. The Markdown pipeline and `requirements.txt` are gone |
| 5 | Production CLI under 2,100,000 bytes, sizes reported | ✅ +0 bytes on macOS. Linux musl not measured |
| 6 | Independent security review in SCRATCHPAD.md | ✅ 8 low findings, 7 fixed, 1 documented |
| 7 | Every C# capability is done or a documented gap (this page) | ✅ |
| 8 | The website keeps its URLs | ✅ every `/docs/<chapter>/` is built. Test: `test_site_is_repeatable_and_keeps_every_chapter_url` |
| 9 | Reference pages come only from code. Nothing generated is committed | ✅ |
| 10 | Drift checks fail CI on a stale name, code block or signature | ✅ `tests/docs_drift.rs` |
| 11 | `docs.yml` rebuilds on a release tag and on main, with one set per release | ✅ build and artifact. deploy job present, off |

## Documented differences

| Difference | Why |
| --- | --- |
| Website URLs stay `/docs/<chapter>/`, not C# `/guide/<slug>` | The website's existing URLs are kept |
| No XML examples or format switch | The new language has no XML dialect |
| Raw HTML in Markdown is escaped | Stricter than Markdig |
| Only local, `#` and https links become hrefs | Security review requirement |
| Served from memory, no temp folder or route script | Smaller and has no file writes |
