# AI chat

`kscript/ai` sends a list of chat messages to a model server and returns the reply as text. It has an offline fake for tests.

## Set up

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/http@rc
kscript lib add kscript/client@rc
kscript lib add kscript/json@rc
kscript lib add kscript/ai@rc
```

In `kscript.json`, add `"service": true` to the `kscript/client` and `kscript/ai` entries. Then run `kscript lib get` and `kscript lock main.kscript`.

## Try it offline

```kscript service
import "kscript/ai" as ai

let turns = [
    ai.message(ai.Role.system, "Use a single sentence."),
    ai.message(ai.Role.user, "What does a compiler do?")
]
let reply = ai.fake(turns, "It translates your program.")
if not reply.ok => throw Chat "The chat request failed"
echo reply.text
```

```sh
kscript run main.kscript --locked
```

The fake checks the conversation the same way a real request does, and makes no network call.

## Common tasks

### Ask a local model

This uses [Ollama](https://ollama.com) on your own computer. Change `my-model` to a model you have. Replace the `let reply = ai.fake(...)` line and the lines after it.

```kscript more
let answer = ai.chat("http://127.0.0.1:11434/api/chat", "my-model", turns, ai.Adapter.ollama, limit: 128)
if answer.ok { echo answer.text } else { echo "Failed: {answer.code}" }
```

A real request needs the `kscript-services` provider (see [queues](queues.md#set-up) for how to get it). Beside it, list the exact server origin in `kscript-services.json`.

```json
{ "origins": ["http://127.0.0.1:11434"] }
```

```sh
kscript lock main.kscript
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

### Use a hosted service

The default adapter, `ai.Adapter.completions`, speaks the common chat completions format. Pass your key as `token:`. It is sent as a Bearer header. Replace the `ai.fake` line with the lines below. Add the service's HTTPS origin to the provider configuration.

```kscript more
import "kscript/io" as io

let key = io.readText("model.key")->trim()
let hosted = ai.chat("https://api.example.org/v1/chat/completions", "my-model", turns, token: key)
```

Add `kscript/io` with `kscript lib add kscript/io`, and pass `--read` with the folder that holds the key. Never put a key in your source.

### Keep a conversation

Append each answer before the next question.

```kscript more
var history = [ai.message(ai.Role.user, "Name a planet.")]
let first = ai.fake(history, "Mars.")
history->push(ai.message(ai.Role.assistant, first.text))
history->push(ai.message(ai.Role.user, "How far away is it?"))
```

## Options

| Option | Values |
| --- | --- |
| Adapter | `completions` (default), `ollama` |
| `token` | Optional Bearer key |
| `limit` | Output tokens, 1 to 4096, default 512 |

A reply has `ok`, `text` and `code`. On failure `text` is empty and `code` is short: `input`, `denied`, `timeout`, `http` or `protocol`, among others. `denied` means the origin is not in the provider list.

## Limits

| Limit | Detail |
| --- | --- |
| Conversation | Up to 64 messages and 16,384 characters |
| Response | Up to 512 KiB |
| Time | 3.5 seconds, so a slow model times out. Use a small model and a small `limit` |
| Not supported | Streaming, tool calls, embeddings, images |

**Model output is untrusted text.** Do not insert it into a page as trusted HTML, and never run it as a command or a deployment step.

Reference: [kscript/ai](https://kscript.orimovo.co.uk/docs/lib/ai/). For helping a coding agent understand your project, see [MCP](mcp.md) and [KScript for coding agents](llm.md).
