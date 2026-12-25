# The policy of a live page

Decided by the owner on 25 December: a page with a live component gets the wider page policy by itself. Branch `feat/live-state` in both repositories.

| Before | Now |
| --- | --- |
| A site writes `contentSecurityPolicy` in `kscript.json`, else live components work as plain forms | `kscript/routes` sends the policy by itself, only for a page that holds a live component |
| `component.policy` holds the text | `http.livePolicy` holds it |
| ⚠️ `routes.file` and `routes.bytes` send `x.js` as a script | They send it as `application/octet-stream`. Scripts of the site belong in `--public` |

| Rule | Where |
| --- | --- |
| Only `kscript/routes` may call `http.respondLive` and `http.respondScript`, else `KS_GRANT`: from a handler, another package, a name or a function value | `Module::opens` in `src/modules.rs`, `check_steering` in `src/compiler.rs` |
| The component has to be in the page, known by its seal. One that was drawn and left out, or failed, does not count, and neither does an `id` that looks like one | `reply` in `kscript/component` |
| Any other page keeps the strict policy, and a page that names its own keeps that | `page` in `kscript/routes` |
| A page with only `component.links()` holds no component. It needs the line in `kscript.json`, as before | `page` in `kscript/routes` |
| The source of `kscript/http` is a reviewed adapter. `REVIEWED` has the digest of 0.3.0-rc.12 beside the older ones. That of rc.9 is not there, as it still sent downloads as scripts | `src/modules.rs` |

## A file of a visitor as a script

Tried in Chromium on a page with `script-src 'self'`, with `kscript/http` 0.3.0-rc.5: `<script src>` ran `/made/a.js` and `/made/a.mjs` from `routes.bytes`, although both say `attachment`. The name decided the type, and a program may take that name from a visitor.

| Way | Result |
| --- | --- |
| An upload with `->save(upload.name)` | Closed before: the name ends as its first bytes say, so `a.js` is kept as `a.txt` |
| `routes.file` and `routes.bytes` with a name from a visitor, a database or `kscript/storage` | Closed now |
| `component.download` | Closed now, it uses the same answer |
| `routes.files` | Only `--public`, which may not overlap `--write` or `--edit` |
| Text, JSON, XML, HTML, SVG and CSV | `nosniff` refuses them as a script |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --features host --test it -- only_routes_sends` | The rule in the compiler, with stand-ins for the packages |
| `python3 -B tests/live.py CLI --browser` in kscript-libraries | `policies` asks 23 kinds of answer, `sent` 22 downloads and, in the browser, 66 scripts, `chosen` 24 programs. VM and built program |

## Independent review, 25 December

| Finding | Severity | Done |
| --- | --- | --- |
| A page counted as live when it held the text `<section id="live-` and something had drawn the client. With `component.links()` in the layout, or a component that was drawn and left out, `<section id="{slug}">` gave a visitor's `live-x` the wider policy | Medium. It ran only scripts of the site, but the page held no component | The seal of a component drawn for this request has to be in the page. `policies` in `tests/live.py`, seen failing first |
| No test noticed when notes of one request stayed for the next | Test gap | `policies` also runs with one worker, and asks other pages right after a refused press |
| Text, JSON, a page with a visitor's words and a worker were not tried as scripts in the browser | Test gap | `sent` in `tests/live_browser.js` |

Tried without result: 14 more forms of the refused call (`KS_GRANT`), such as a listed import, an `export import`, an action, a computed field and a test, the call as a guard or a route handler (`KS_TYPE`), a package that brings or names itself `kscript/routes`, two requests on one connection, and `--public` inside, around or beside `--write` and `--edit`. Each check of the policy was taken out once and a test failed. The two checks for a server error stand behind each other: a test fails when both are out.

## Deeply nested source on Windows

CI run 51756137429 failed in two Windows jobs. `shell::odd_input_is_an_error_and_no_end` ended with a stack overflow, and `doc_attributes::hostile_attribute_and_doc_input_fails_cheaply` got no answer from `kscript check`, most likely for the same reason. The live components had made each syntax node 24 bytes larger, as `Markup::Told` held 72 bytes. `Told` and `Fits` are in a box now, and a check in `src/syntax.rs` stops the build when `Markup` is larger than 48 bytes.

| Developer build on macOS, least stack for 5,000 open brackets | `kscript shell` | `kscript check` |
| --- | ---: | ---: |
| Main (9d2ec0e4) | 1,079 KiB | 1,094 KiB |
| Before the repair | 1,156 KiB | 1,172 KiB |
| Now | 1,079 KiB | 1,094 KiB |

A release build of main takes 149 KiB for `kscript check`, so only developer builds come near the limit. Main itself has little room left on Windows.

## After the review, 25 December

| Found | Done |
| --- | --- |
| Full run 51774951636 red in WebKit: without the client a key sends a form and returns before the new page is there. The pages navigate as they should | One helper in the browser tests of kscript-libraries waits for the new page after every such click or key, also in `board_browser.js` |
| A record's code `4711` could stand in a seal by chance, so `tests/live.py` could fail on a correct page | The code holds `~` now |
| A 404 page with a component keeps the wider policy | `policies` also asks a 404 page without one right after one with one, on one worker, and a 404 page that shows the asked address. Each seen failing with the product changed. A server error drops its body, so it draws no component |
| Main to f2b809f5 joined in | Three files with both sides kept, and the list of reviewed adapters holds both new entries |
