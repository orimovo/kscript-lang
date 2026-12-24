# MCP server

`kscript mcp` is a Model Context Protocol server for coding agents. It works offline and gives an agent the docs of the version you have, and a way to check its code before it shows it to you.

```json
{"method": "tools/call", "params": {"name": "lookup", "arguments": {"name": "kscript/mail.compose"}}}
```

| Tool | Takes | Gives |
| --- | --- | --- |
| `search_docs` | `query`, `limit` | Guide sections, functions, types, methods, commands and error codes, best first, each with its page |
| `read_doc` | `page`, `from` | A page as Markdown. A long one ends with the line to go on from. No page: the list |
| `lookup` | `name` | Parameters, result and notes of `kscript/mail.compose`, `kscript/mail`, `string->upper`, `KS_GRANT` or `kscript run` |
| `check_code` | `code` or `file` | `ok` and the diagnostics of the compiler, with their places |
| `format_code` | `code` or `file` | The formatted text. No file is changed |
| `run_code` | `code` | Output, exit code and diagnostic of a run [without any grant](#what-code-may-do) |
| `list_make_commands` | | What `kscript make` can create, and where, and the commands that start a project |

## Set up

The developer CLI from the normal installer includes it. A `--production` install does not. Run these inside your project.

```sh
kscript lib add kscript/mcp
kscript mcp --env local
```

`lib add` records `kscript/mcp` in `kscript.json` with the `dev` and `local` labels. The second command waits for JSON-RPC messages on standard input. Your agent starts it for you.

## Connect a client

`kscript make project` writes `.mcp.json` into a new project, and `kscript agents` adds the server to the file of a project that selects `kscript/mcp`. Claude Code reads that file.

```json
{
  "mcpServers": {
    "kscript": {"command": "kscript", "args": ["mcp", "--env", "local"]}
  }
}
```

| Client | What to do |
| --- | --- |
| Claude Code | Nothing: it finds `.mcp.json` |
| VS Code, Cursor | Nothing: the KScript extension offers the server for each trusted folder |
| Another client | Copy the entry above. Add `"--dir", "/path/to/project"` before `--env` when it starts servers from elsewhere |
| A client that needs an address | [Serve over HTTP](#serve-over-http) |

`kscript agents` never changes another entry. It leaves the file alone when it is a link, is no plain JSON or has a server that runs `kscript mcp` under any name. `kscript agents --check` reports a missing entry.

## Serve over HTTP

```sh
kscript mcp --http --env local
```

This prints an address, `http://127.0.0.1:4181/mcp`, and an `Authorization: Bearer` line on standard error. Give both to the client. The token is new at each start. `--port N` takes another port.

| Request | Answer |
| --- | --- |
| `POST` with one JSON-RPC message or batch | 200 with JSON, or 202 for a notification |
| `GET`, `DELETE` | 405. There are no streams and no sessions |
| No token or a wrong one | 401 |
| An `Origin` header, or a `Host` other than this address or `localhost` with its port | 403, so no web page can use the server |
| Another content type, another protocol version | 415, 400 |
| Over 256 KiB, over 5 seconds to send or to read the answer, or a ninth connection | 413, or closed |

It listens on `127.0.0.1` only. There is no option for another address or for a server without a token.

## What an agent can read

| Address | Content |
| --- | --- |
| `kscript://docs/guide/{page}` | A guide page, such as `language` |
| `kscript://docs/lib/{library}` | A library page, such as `mail` |
| `kscript://language/calls` | The same language catalogue as `kscript describe` |
| `kscript://make/templates` | The templates of `kscript make` |

The docs are the guide in the CLI and the installed library catalogue. Nothing of your project is in them. An address outside this list is refused.

## What code may do

| | `check_code`, `format_code` | `run_code` |
| --- | --- | --- |
| Reads | `code`, or one `.kscript` file below the project folder, up to 1 MiB, that is no link. A formatted text over 512 KiB is `KS_LIMIT`. Any other name is `KS_GRANT`, whether or not something is there | `code` up to 64 KiB |
| Imports | What the project declares. Without a project, any installed library | Any installed library that needs no delegation. No project file |
| Writes | Nothing | Nothing |
| Runs | Nothing | One script at a time, in its own process and an empty folder, for 5 seconds, with 64 MB and 64 KiB of output |
| Grants | | None: no files, network, environment, services, programs or questions. A script that asks a person, keeps a file or opens a database needs a terminal |
| Time for one message | A batch starts nothing more after 15 seconds. What is left is `KS_TIMEOUT` | The same |

A run ends with the server's answer. When you stop the server in the middle of one, the script goes on until its 5 seconds are over, and its folder `kscript-mcp-…` stays in the temporary folder of the computer.

## Protocol

| | |
| --- | --- |
| Versions | `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`. An unknown one gets the first |
| Batch | Up to 32 messages |
| One message line | Up to 256 KiB |
| Left out | Prompts, server-sent streams, sessions and OAuth |

## Give an agent more context

The server knows the language and the libraries, not your application. These commands help there.

| Command | What it gives |
| --- | --- |
| `kscript agents` | Writes a project guide into `AGENTS.md` and `.kscript/agents/`. `kscript agents --check` finds drift |
| `kscript context` | Commands and tools available here |
| `kscript docs --quickstart` | Short syntax guide with your installed libraries |

[KScript for coding agents](llm.md) explains these in detail.

## Errors

| Code | Fix |
| --- | --- |
| `KS_MCP_ENVIRONMENT` | Use `--env dev` or `--env local`. MCP never runs as production or CI |
| `KS_MCP_UNAVAILABLE` | Install the developer CLI |
| `KS_MCP_DEPENDENCY` | Add the package with `kscript lib add kscript/mcp` |
| `KS_MCP_IO` | The client connection broke, or the port of `--http` is taken. Restart it, or use `--port` |
| `KS_CATALOG` | The installed libraries are older than the CLI. Run `kscript update` |
| `KS_USAGE` | `--dir` needs a folder that is no link |

## Writing your own MCP server

KScript has no library for building your own MCP server. `kscript/mcp` is the protocol half of the `kscript mcp` command only. See its [reference](https://kscript.orimovo.co.uk/docs/lib/mcp/).
