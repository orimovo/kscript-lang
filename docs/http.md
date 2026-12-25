# Routes, APIs and middleware

A `routes` block maps methods and paths to your functions. Each handler asks for what it needs, and the result type picks the response.

The block comes from [kscript/routes](https://kscript.orimovo.co.uk/docs/lib/routes/). The listener and raw requests come from [kscript/http](https://kscript.orimovo.co.uk/docs/lib/http/).

## Smallest API

```sh
kscript make app shop --api --database none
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

Open `http://127.0.0.1:8000/ping`. Use `--port 0` for any free port, or write [`"http": {"port": 8080}`](settings.md#the-port-of-a-site) in `kscript.json`. `GET` also answers `HEAD`.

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
| A struct | A JSON object, or a form [read by the declared types](web.md#forms), with [files](#files) if the struct names any | 422, or 400 for broken JSON |
| `http.Request` | The raw request | |
| `auth.User` or `oidc.Account` | The signed-in person | 401 |

A final `:name*` segment takes the rest of the path. You can also type a path: `get(/notes/:id<int>, show)`. See [typed route literals](language.md#typed-route-literals).

### JSON with other names

A webhook has its own names, often in nested objects. Say once where each field comes from, and the handler keeps a struct of your own.

```kscript fragment
import "kscript/routes" as routes

struct Repo { name: string, stars: int, login: string }
json RepoApi for Repo {
    stars: "stargazers_count"
    login: "owner.login"
}

fn store(repo: Repo): string => "{repo.login} has {repo.stars} stars"
fn saveAll(repos: list<Repo>): string => "{repos.length} saved"

routes {
    post("/repos", store)->reads(RepoApi)
    post("/repos/all", saveAll)->reads([RepoApi])
}
```

A wrong body answers 422 under the names that were sent, such as `owner.login`. See [JSON mappings](language.md#json-mappings).

With the mapping in brackets the body is a list, and a problem names the item too, such as `[1].owner.login`.

[`kscript make type Repo --sample data/repo.json`](scaffolding.md#make-a-type-from-json) writes the struct and the mapping for you.

## Responses

| Handler returns | Reply |
| --- | --- |
| `string` | 200 `text/plain` |
| `view.Html` | 200 `text/html` (see [web pages](web.md)) |
| A struct, list or map | 200 JSON |
| `routes.Redirect` | 303 by default |
| `web.Response` | What you set |

Build a `web.Response` with `routes.text`, `routes.html`, `routes.json` or, for [files](#files), `routes.bytes` and `routes.file`. `json` takes encoded text.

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

## Files

⚠️ Needs a KScript newer than 0.16.0.

A form with a picture reaches a handler as a checked value, and a handler answers with a file.

```kscript service
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/web" as web

struct Photo with [http.Upload] {
    rule size <= 5000000
    rule type in ["image/png", "image/jpeg"]
}
struct NewAlbum { title: string, photo: Photo }

fn store(album: NewAlbum): web.Response {
    if not album.photo->save(album.photo.name) => return routes.text("That name is taken", http.conflict)
    return routes.text("Saved", http.created)
}
fn show(name: string): web.Response => routes.file(http.file(name), show: true)
fn sums(): web.Response => routes.bytes("date,sum\n"->toBytes(), "sums.csv")

routes {
    post("/albums", store)
    get("/photos/:name", show)
    get("/sums.csv", sums)
}
```

```sh
kscript serve main.kscript --write photos --read photos --locked
```

| You write | You get |
| --- | --- |
| `photo: http.Upload`, or a struct with it | A file from a form with `enctype="multipart/form-data"`: `name`, `type`, `size`, `->bytes()` and `->save(name)`. `type` comes from the contents, not from the browser |
| `rule size <= N` | The largest file. The largest form follows from it. Without the line a file has 1 MiB |
| `routes.bytes(data, name)` | A download of bytes that you made |
| `routes.file(http.file(name))` | A file of any size below `--read`, with parts for a player, or 404 |
| `show: true` | A picture, PDF, sound, video or text opens in the browser |

A form over 1 MiB waits below `--write` and not in memory. The guards of the route, the other parameters of the handler and its own `->can` come before it is read. All rules are in the [reference](https://kscript.orimovo.co.uk/docs/lib/routes/) and the [security guide](security.md#files-from-outside).

### Files of other servers

```kscript service
import "kscript/client" as client

let picture = client.getBytes("https://images.example.org/cat.png")
if picture.ok { echo picture.body.length }

let film = client.download("https://media.example.org/film.mp4", "film.mp4", timeout: 10m, maxBytes: 2000000000)
echo film.ok ? film.sha256 : film.code
```

`download` writes straight into the `--write` folder. It also needs `"write": true` beside `"service": true` on `kscript/client` in `kscript.json`. In a request the five seconds of the request end it, so download large files in a [job](queues.md).

## Named routes and redirects

`->name(word)` names a route. `routes.url(word, id: 7)` builds its path and `routes.redirect(word, id: 7)` redirects to it. Values are percent-encoded. An unknown name fails the check.

For a redirect to another site, use `routes.external("https://...")`. List that origin under `http.redirectOrigins` in `kscript.json`.

## Errors

Throw anywhere in a handler or a guard. The type of the error decides the status.

| Thrown | Status |
| --- | --- |
| `BadRequest` | 400 |
| `Unauthorized` | 401 |
| `Forbidden` | 403 |
| `NotFound` | 404 |
| `Conflict` | 409 |
| `Validation` | 422 |
| `TooManyRequests` | 429 |
| `Unavailable`, also when a database does not answer | 503 |
| `error Name(status: 409)` of your own | [What it says](errors.md#tell-a-visitor-of-a-site) |
| Anything else | 500 |

```kscript service
import "kscript/routes" as routes

error SeatTaken(status: 409, exposed)

fn slow(): bool => throw TooManyRequests "One a minute" { retryAfter: 1m }
fn book(seat: int): string {
    if seat == 7 => throw SeatTaken "That seat is taken"
    return "Booked"
}

routes {
    post("/seats/:seat", book)
    post("/late/:seat", book)->use(slow)
}
```

`/seats/7` answers 409 with `That seat is taken`, because its declaration says `exposed`. `/late/7` answers 429 with `Retry-After: 60`, and nobody sees `One a minute`: the message of an error that is not `exposed` never leaves the server.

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
    User->create(input)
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
| The database does not answer | 503 without a body |

⚠️ Count each address and everyone together, as here. A guest can have many addresses. While the second limit is spent, nobody can send the form, so set it well above a busy minute.

A route that asks must name a budget. The [language reference](language.md#ask-a-model-about-a-field) has every rule. Needs `kscript/routes` 0.6.0-rc.7, `kscript/orm` 0.1.0-rc.23 and a KScript after 0.16.0.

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
kscript make app shop --api   # creates routes/api.kscript and a model that is saved
```

See [bootstrap](language.md#bootstrap-and-project-folders).

## Below the routes block

For full control, call `http.receive()` and `http.respond(request, status, body)` yourself. To call other services, use [kscript/client](https://kscript.orimovo.co.uk/docs/lib/client/). [kscript/openapi](https://kscript.orimovo.co.uk/docs/lib/openapi/) writes API descriptions, [kscript/shared](https://kscript.orimovo.co.uk/docs/lib/shared/) holds rate limit counters and [kscript/web](https://kscript.orimovo.co.uk/docs/lib/web/) has dispatch helpers.

## Limits and permissions

| Item | Rule |
| --- | --- |
| Grant | `"listen": true` on `kscript/routes` in `kscript.json`, then `kscript lock` |
| Listener | Loopback by default. `--listen-public` exposes plain HTTP, so use a TLS proxy |
| Request | 917,504 bytes of body. A form for a struct is at most 8,192 characters, not counting its files |
| Files in a form | At most what their types allow, up to 1 GiB. Over 1 MiB needs `--write` |
| Not text | A body of another type arrives in `request.bytes` |
| Workers | `--workers 1..32`, default 1. Each request starts with fresh state |
| Time | Five seconds for each request |
| CORS | Not built in. Serve the page and API from one origin, or add the headers in your proxy |

See [serving HTTP](security.md#serving-http), [server sockets](security.md#server-sockets) and [sign-in](auth.md).
