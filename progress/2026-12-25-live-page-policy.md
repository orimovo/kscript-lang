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
| The component has to be in the page. One that was drawn and left out, or failed, does not count | `reply` in `kscript/component` |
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

## Deeply nested source on Windows

CI run 51756137429 failed in two Windows jobs. `shell::odd_input_is_an_error_and_no_end` ended with a stack overflow, and `doc_attributes::hostile_attribute_and_doc_input_fails_cheaply` got no answer from `kscript check`, most likely for the same reason. The live components had made each syntax node 24 bytes larger, as `Markup::Told` held 72 bytes. `Told` and `Fits` are in a box now, and a check in `src/syntax.rs` stops the build when `Markup` is larger than 48 bytes.

| Developer build on macOS, least stack for 5,000 open brackets | `kscript shell` | `kscript check` |
| --- | ---: | ---: |
| Main (9d2ec0e4) | 1,079 KiB | 1,094 KiB |
| Before the repair | 1,156 KiB | 1,172 KiB |
| Now | 1,079 KiB | 1,094 KiB |

A release build of main takes 149 KiB for `kscript check`, so only developer builds come near the limit. Main itself has little room left on Windows.
