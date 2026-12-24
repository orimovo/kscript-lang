# Routes, APIs and middleware

A `routes` block maps methods and paths to your functions. Each handler asks for what it needs, and the result type picks the response.

The block comes from [kscript/routes](https://kscript.orimovo.co.uk/docs/lib/routes/). The listener and raw requests come from [kscript/http](https://kscript.orimovo.co.uk/docs/lib/http/).

## Smallest API

```sh
kscript make app shop --api
cd shop
kscript serve --locked
```

Or write `main.kscript` yourself.

```kscript service
import "kscript/routes" as routes

fn ping(): string => "pong"

routes {
    get("/ping", ping)
}
```

Open `http://127.0.0.1:8000/ping`. Use `--port 0` for any free port. `GET` also answers `HEAD`.

## Methods, paths and inputs

```kscript service
import "kscript/http" as http
import "kscript/routes" as routes

struct Note { id: int, title: string }
struct NewNote { title: string }

fn index(page: int = 1): string => "page {page}"
fn show(id: int): Note => {id: id, title: "Hello"}
fn create(input: NewNote): routes.Redirect {
    echo input.title
    return routes.redirect(notes)
}
fn agent(request: http.Request): string => request->header("User-Agent") ?? "unknown"

routes {
    get("/notes", index)->name(notes)
    get("/notes/:id", show)->name(note)
    post("/notes", create)
    get("/agent", agent)
}
```

The verbs are `get`, `head`, `post`, `put`, `patch`, `delete`, `options`, `any` and `match(path, [methods], handler)`. The first match wins.

| Parameter | Filled from | Bad value |
| --- | --- | --- |
| A name in the path, such as `id` | The path segment | 404 |
| A scalar with a default or `?` | The query string | 422 |
| A struct | A JSON object, or a URL-encoded form [read by the declared types](web.md#forms) | 422, or 400 for broken JSON |
| `http.Request` | The raw request | |
| `auth.User` or `oidc.Account` | The signed-in person | 401 |

A final `:name*` segment takes the rest of the path. You can also type a path: `get(/notes/:id<int>, show)`. See [typed route literals](language.md#typed-route-literals).

## Responses

| Handler returns | Reply |
| --- | --- |
| `string` | 200 `text/plain` |
| `view.Html` | 200 `text/html` (see [web pages](web.md)) |
| A struct, list or map | 200 JSON |
| `routes.Redirect` | 303 by default |
| `web.Response` | What you set |

Build a `web.Response` with `routes.text`, `routes.html` or `routes.json`. `json` takes encoded text.

```kscript service
import "kscript/routes" as routes
import "kscript/web" as web

fn health(): web.Response => routes.json('{"ok":true}')

fn busy(): web.Response {
    return routes.text("Try later", 429)->withHeader("Retry-After", "30")
}

routes {
    get("/health", health)
    get("/busy", busy)
}
```

`withHeader` accepts only a fixed list: cache, security policy, rate-limit and `WWW-Authenticate` headers. `addCookie` adds a typed cookie.

## Named routes and redirects

`->name(word)` names a route. `routes.url(word, id: 7)` builds its path and `routes.redirect(word, id: 7)` redirects to it. Values are percent-encoded. An unknown name fails the check.

For a redirect to another site, use `routes.external("https://...")`. List that origin under `http.redirectOrigins` in `kscript.json`.

## Errors

`throw NotFound "..."` answers 404, `Forbidden` 403 and `Validation` 422. Any other error answers 500 with an empty body. The message is never sent to the client.

`web.refuse("title", "That title is taken")` ends a handler with 422 and names the field. The client gets your words in the JSON, or the person gets [the form back](web.md#show-a-refused-form-again).

## Ask the database about a form

`->asks(budget)` lets the declared type of the body ask a model: is this email free, does this team exist. The client gets those problems together with all others.

```kscript fragment
import "kscript/http" as http
import "kscript/orm" as orm
import "kscript/routes" as routes
import "kscript/shared" as shared

orm Team { id: orm.Id, name: string }
orm User { id: orm.Id, email: email(unique), team: Team.Id }

struct Signup {
    id: int
    email: email
    team: Team.Id
    ask email free in User.email
    ask team exists in Team
}

fn budget(request: http.Request): bool {
    let who = request->header("X-Real-IP") ?? "unknown"
    // One address first, then everyone together.
    return shared.take("asks:{who}", limit: 20, per: 1m).allowed and shared.take("asks", limit: 600, per: 1m).allowed
}

fn signup(input: Signup): string {
    User->create(input)->orRefuse()
    return "Saved {input.email}"
}

routes {
    post("/users", signup)->asks(budget)
}
```

| Case | Answer |
| --- | --- |
| The email is taken and the team is missing | 422 with both, or the page of [`->refused(page)`](web.md#show-a-refused-form-again) |
| The budget is spent | 429, and the handler does not run |
| The database does not answer | 500 without a body |

⚠️ Count each address and everyone together, as here. A guest can have many addresses. While the second limit is spent, nobody can send the form, so set it well above a busy minute.

A route that asks must name a budget. The [language reference](language.md#ask-a-model-about-a-field) has every rule. Needs `kscript/routes` 0.6.0-rc.7, `kscript/orm` 0.1.0-rc.19 and a KScript after 0.16.0.

## Guards and groups

A guard is a function that returns `bool`. It runs only when its route matches. It can take path values, the request or the signed-in user.

```kscript service
import "kscript/http" as http
import "kscript/routes" as routes

fn version(request: http.Request): bool => request->header("X-API-Version") == "1"
fn open(id: int): bool => id > 0
fn show(id: int): string => "challenge {id}"
fn stats(): string => "ok"

routes {
    group("/api", use: version, failure: http.badRequest) {
        get("/challenges/:id", show)->use(open)
        get("/stats", stats)
    }
}
```

A refusal answers 403 unless you give `failure:`. `->can(policy)` reads as a permission check and works the same way. Outer group guards run first. See [guards on functions](language.md#guards-on-functions).

## Split routes into files

List route files in a `bootstrap` block in the entry file. Each file holds one `routes` block. `prefix:` and `use:` apply to that file only, so guard every file that serves a protected path.

```sh
kscript make app shop --api   # creates routes/site.kscript and routes/api.kscript
```

See [bootstrap](language.md#bootstrap-and-project-folders).

## Below the routes block

For full control, call `http.receive()` and `http.respond(request, status, body)` yourself. To call other services, use [kscript/client](https://kscript.orimovo.co.uk/docs/lib/client/). [kscript/openapi](https://kscript.orimovo.co.uk/docs/lib/openapi/) writes API descriptions, [kscript/shared](https://kscript.orimovo.co.uk/docs/lib/shared/) holds rate limit counters and [kscript/web](https://kscript.orimovo.co.uk/docs/lib/web/) has dispatch helpers.

## Limits and permissions

| Item | Rule |
| --- | --- |
| Grant | `"listen": true` on `kscript/routes` in `kscript.json`, then `kscript lock` |
| Listener | Loopback by default. `--listen-public` exposes plain HTTP, so use a TLS proxy |
| Request | 512 KiB body. A JSON or form body for a struct is at most 8192 characters |
| Text only | Bodies are UTF-8. There is no multipart upload |
| Workers | `--workers 1..32`, default 1. Each request starts with fresh state |
| Time | Five seconds for each request |
| CORS | Not built in. Serve the page and API from one origin, or add the headers in your proxy |

See [serving HTTP](security.md#serving-http), [server sockets](security.md#server-sockets) and [sign-in](auth.md).
