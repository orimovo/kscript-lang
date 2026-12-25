# The policy of a live page

⚠️ Not decided. It gives a page more rights without a line in `kscript.json`, so the owner decides. It stands alone on `feat/live-policy` in both repositories, and nothing else needs it.

| Before | With it |
| --- | --- |
| A site writes `contentSecurityPolicy` in `kscript.json`, else live components work as plain forms | `kscript/routes` sends the policy by itself, only for a page on which a component was drawn |
| `component.policy` holds the text | `http.livePolicy` holds it |

| Rule | Where |
| --- | --- |
| Only `kscript/routes` may call `http.respondLive`, else `KS_GRANT`: from a handler, another package, a name or a function value | `Module::opens` in `src/modules.rs`, `check_steering` in `src/compiler.rs` |
| Any other page keeps the strict policy, and a page that names its own keeps that | `page` in `kscript/routes` |
| The source of `kscript/http` is a reviewed adapter. `http_set` has the digest of 0.3.0-rc.9 | `src/modules.rs` |

Check: `python3 -B tests/live.py KSCRIPT --browser` in kscript-libraries at the same branch, Chromium. `policies` and `chosen` hold these rules. Run on macOS on 25 December.
