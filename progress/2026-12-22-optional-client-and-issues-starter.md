# Optional browser client and the issues starter (plan step 10)

Unreleased. The client is in kscript-libraries and changes no compiler or runtime code. `kscript make app DIR --issues` is in builds with `host`.

| Case | Scripts on | Scripts off, or the client blocked |
| --- | --- | --- |
| Loading | Busy, announced, one POST for a double click | One POST and a redirect. A reload does not post again |
| Focus | Same element, selection and unsaved text. A removed field moves the focus to the component | Not applicable: the page loads again |
| Retry | A lost answer is read once and never posted again. A draft survives and can be sent again | The page shows the saved state |
| Conflict | Latest state with the draft kept, then a second try saves once | 409 page with the latest state, then a second try saves once |

| Check | Where |
| --- | --- |
| `python3 -B tests/component_client.py CLI SERVICES --browser` | kscript-libraries, VM and standalone |
| `python3 -B tests/issues_web.py CLI SERVICES --browser` | kscript-libraries, VM and standalone |
| `python3 -B tests/catalog.py` | kscript-libraries |
| `cargo test --locked --all-features --test issues_starter` | Here |

Gaps: Chromium on macOS arm64 only. CI runs the HTTP half, not the browsers. Firefox, Safari and screen readers are untested. ⚠️ Sign-in with `kscript/auth` fails in real browsers unless the page sends `Referrer-Policy: same-origin` ([STEP10-1](../SCRATCHPAD.md)).
