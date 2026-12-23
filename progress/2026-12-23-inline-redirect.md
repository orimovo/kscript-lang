# Inline route bodies can redirect

Unreleased, `host` builds; compiler fix. `get("/login") { return routes.external(url) }` passed `kscript check`, then failed with `KS_FIELD` and sent no reply. The compiler treated the redirect as the library's response type. An inline body now picks the reply hook by the exact result type, as a named handler does ([rules](../docs/language.md#handlers-by-kind)).

| Case | Result |
| --- | --- |
| Inline `routes.external` to an origin in `http.redirectOrigins` | 302 or 303 with `Location` |
| An origin that is not listed, or a target that is not `https://` | Still refused by `kscript/http` and `kscript/routes` |
| A redirect on one path and text or a response on another | `KS_TYPE` from `kscript check` |

⚠️ An inline body returning a struct of your own still passes `check` and fails with `KS_FIELD`. Use a named handler for JSON.

Check: `cargo test --locked --all-features --test handler_injection inline` (VM and standalone). The origins were checked by hand with `kscript serve` on macOS arm64.
