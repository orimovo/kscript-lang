# Fixture library catalogue

Test data for the offline catalogue tests. `python3 -B tools/catalogue.py fixture --output DIR` builds it in the release format and marks it with `"fixture": true`.

| Package | Contents |
| --- | --- |
| `kscript/mcp`, `kscript/debug`, `kscript/lsp` | Protocol handlers written for tests from the MCP, DAP and LSP specifications |
| `kscript/ide` | The `kscript ide` command contract |

These are not copies of kscript-libraries packages. Add only what a host-side test needs. A case that runs real library code calls `support::needs_released_catalogue!()` and runs against the release in [catalogue.json](../../../catalogue.json). The [compatibility job](../../../.github/workflows/compatibility.yml) catches drift between these handlers and the real ones.
