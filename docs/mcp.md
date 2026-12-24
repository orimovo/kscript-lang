# MCP server

`kscript mcp` is a Model Context Protocol server for coding agents. It gives an agent one thing to read: the call signatures of the KScript language.

It is read-only. It has no tools, so an agent cannot run, check or edit code through it.

## Set up

The developer CLI from the normal installer includes it. A `--production` install does not. Run these inside your project.

```sh
kscript lib add kscript/mcp
kscript mcp --env local
```

`lib add` records `kscript/mcp` in `kscript.json` with the `dev` and `local` labels. The second command waits for JSON-RPC messages on standard input. Your agent starts it for you.

## Connect a client

Add it to your client's MCP configuration. The exact file and key names depend on the client. Start the server in your project folder.

```json
{
  "mcpServers": {
    "kscript": {
      "command": "kscript",
      "args": ["mcp", "--env", "local"]
    }
  }
}
```

A client can also set `KSCRIPT_ENV=dev` and run `kscript mcp`.

## What an agent can read

| Request | Answer |
| --- | --- |
| `initialize` | Server name `kscript` and its version, protocol `2025-06-18` |
| `resources/list` | One resource, `kscript://language/calls` |
| `resources/read` | JSON with the same language catalogue as `kscript describe` |
| `ping` | An empty reply |

Anything else is refused. Each message line is limited to 64 KiB.

## Give an agent more context

The MCP resource covers the language, not your project or its libraries. Use these commands as well. The agent can run them in a terminal.

| Command | What it gives |
| --- | --- |
| `kscript agents` | Writes a project guide into `AGENTS.md` and `.kscript/agents/`. `kscript agents --check` finds drift |
| `kscript context` | Commands and tools available here |
| `kscript describe kscript/NAME` | Exports, grants and examples of one library |
| `kscript docs --quickstart` | Short syntax guide with your installed libraries |
| `kscript docs --print language` | One chapter as Markdown |
| `kscript check --json` | Diagnostics an agent can act on |

[KScript for coding agents](llm.md) explains these in detail.

## Errors

| Code | Fix |
| --- | --- |
| `KS_MCP_ENVIRONMENT` | Use `--env dev` or `--env local`. MCP never runs as production or CI |
| `KS_MCP_UNAVAILABLE` | Install the developer CLI |
| `KS_MCP_DEPENDENCY` | Add the package with `kscript lib add kscript/mcp` |
| `KS_MCP_IO` | The client connection broke. Restart it |

## Writing your own MCP server

KScript has no library for building your own MCP server. `kscript/mcp` is the handler inside the `kscript mcp` command only. See its [reference](https://kscript.orimovo.co.uk/docs/lib/mcp/).
