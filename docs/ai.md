# AI chat

`kscript/ai` asks a language model, gives checked values back and lets the model call your functions. The program says what to ask. A separate program, `kscript-services`, knows the server, the key and which models are allowed.

⚠️ Needs a KScript newer than 0.16.0.

## Set up

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/ai@rc
```

In `kscript.json`, add `"service": true` to the record of `kscript/ai`. Then run `kscript lib get`.

To try it, save the `kscript-services` file for your system from the [library releases](https://github.com/orimovo/kscript-libraries/releases) beside `kscript`, as `kscript-services`.

## Try it offline

```kscript service
import "kscript/ai" as ai

ai.fake(["It translates your program."])
echo ai.ask("What does a compiler do?", system: "Use a single sentence.").text
```

```sh
kscript lock main.kscript
kscript run main.kscript --service local --locked
```

`ai.fake` answers in the order of its list and makes no network call. It throws where a real model is set up. For an `ai` block, give every field, also `null` for an empty one.

## Ask a real model

Name the model in `kscript-services.json` beside your own copy of the provider. The key stays in a file that only you may read, never in your source.

```json
{
  "ai": {
    "default": "claude",
    "models": {
      "claude": { "adapter": "claude", "keyFile": "/srv/books/private/claude.key" },
      "local": { "adapter": "ollama", "model": "llama3.2" }
    }
  }
}
```

```sh
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

Take the `ai.fake` line out. The [provider's guide](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#ask-a-model) has every option, also for other servers.

| Argument of `ask` | Meaning |
| --- | --- |
| `system` | How the model should behave |
| `messages` | What was said before: `[ai.user("Hi"), ai.assistant("Hello")]` |
| `using: "local"` | Another entry of the settings |
| `model` | Another model that the entry allows |
| `maxTokens` | The longest answer. Default 16,000, or what the entry allows |
| `timeout` | 1s to 15m for each answer. Default 2m |
| `retries` | 0 to 5 more tries when the server is busy. Default 2 |
| `tools`, `maxSteps` | Functions that the model may call |
| `partial` | Return an answer that was cut off instead of throwing |

A reply has `text`, `stop`, `model`, `inputTokens`, `outputTokens`, `requestId` and `attempts`.

## Get values back

An `ai` block names the fields you want.

```kscript service
import "kscript/ai" as ai

enum Category { bug, wish, question }
type Urgency with [int] { min: 1, max: 5 }

ai Ticket(about: "A report of a customer") {
    category: Category
    urgency: Urgency
    summary: string
    order: int?
}

ai.fake([{category: "bug", urgency: 5, summary: "The shop page is blank", order: null}])
let ticket = Ticket->answer("The shop page has been blank since noon!")
if ticket.category == Category.bug and ticket.urgency > 3 { echo ticket.summary }
```

Every field is there and has its type, or `answer` throws. The model gets one more try when a value is wrong.

| Field | Allowed |
| --- | --- |
| Values | `string`, `int`, `float`, `bool`, enums, your own `with [string]` and `with [int]` types |
| Text of a type | `email`, `uuid`, `slug`, `handle`, `duration`, `money`, `semver`, `ip` (version 4), `port` |
| Lists | Lists of the types above |
| Another block | `ai Order(parts: [Line]) { lines: list<Line> }` |
| Nothing | `?`, as in `order: int?` |
| Not allowed | `map`, `any`, defaults, lists of an enum or of your own type, more than 32 fields |

## Let it call your functions

```kscript service
import "kscript/ai" as ai

ai OrderStatus(about: "Looks up one order of this shop") {
    id: int
    fn run(input: OrderStatus): string {
        if input.id > 100 => throw Missing "There is no such order"
        return {id: input.id, status: "sent"}->toJson()
    }
}

ai.fake([ai.calls(OrderStatus, {id: 42}), "Order 42 is sent."])
echo ai.ask("Where is order 42?", tools: [OrderStatus]).text
```

- `run` gets checked values. A wrong input never reaches it.
- What it returns or throws goes to the model, so throw nothing secret.
- ⚠️ The model decides when to call. Check in `run` what this person may see or do.

## In a page

A page has five seconds. Ask in one request and read the answer in a later one.

```kscript service
import "kscript/ai" as ai
import "kscript/routes" as routes

fn ask(): string => ai.start("Write a story about a lighthouse", timeout: 5m)
fn read(task: ai.Task): string => ai.result(task)?.text ?? "Not yet"

routes {
    post("/story", ask)
    get("/story/:task", read)
}
```

`ai.result` gives null while the model is busy. An answer stays for a day. ⚠️ Whoever has the task can read the answer. `ai.cancel(task)` stops it.

## When there is no answer

```kscript service
import "kscript/ai" as ai

ai.fake([ai.fails("overloaded")])
try {
    echo ai.ask("Tell me about tea", maxTokens: 500).text
} catch ai.AiError as err {
    echo "{err.code} after {err.attempts} tries: {err.message}"
}
```

| `err.code` | Meaning |
| --- | --- |
| `rateLimit`, `overloaded`, `server`, `timeout`, `network` | The server is busy or cannot be reached |
| `length` | Cut off by `maxTokens`. The text so far is in `err.partial` |
| `refused` | The model did not want to |
| `shape`, `schema` | A value was wrong twice |
| `input`, `tooLarge` | The question is wrong or too large |
| `auth`, `permission`, `billing`, `spendLimit`, `notFound` | The key, the account or the model |
| `denied`, `notConfigured`, `configuration` | The provider's settings |

## Test it

```kscript test
import "kscript/ai" as ai

ai.fake(["Tea", ai.says("Coffee", when: "morning")])
assert(ai.ask("What to drink in the morning?").text == "Coffee")
assert(ai.ask("What to drink?").text == "Tea")
assert(ai.asked()[0].messages[0].content == "What to drink in the morning?")
```

Run it with `kscript test --service local`.

## Limits

| Limit | Detail |
| --- | --- |
| Question | Up to 1,024 messages and 900,000 bytes |
| Answer | Up to 1,000,000 bytes |
| Not here | Text that appears word by word, pictures and files, batches |

**Model output is untrusted text.** Never use it as HTML, a command or SQL without a check.

Reference: [kscript/ai](https://kscript.orimovo.co.uk/docs/lib/ai/). For helping a coding agent understand your project, see [MCP](mcp.md) and [KScript for coding agents](llm.md).
