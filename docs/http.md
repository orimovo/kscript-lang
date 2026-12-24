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
| A struct | A JSON object or a form body, with [files](#files) if the struct names any | 422, or 400 for broken JSON |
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

```kscript fragment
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

```kscript fragment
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

`throw NotFound "..."` answers 404, `Forbidden` 403 and `Validation` 422. Any other error answers 500 with an empty body. The message is never sent to the client.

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
| Request | 917,504 bytes of body. A form for a struct is at most 8,192 characters, not counting its files |
| Files in a form | At most what their types allow, up to 1 GiB. Over 1 MiB needs `--write` |
| Not text | A body of another type arrives in `request.bytes` |
| Workers | `--workers 1..32`, default 1. Each request starts with fresh state |
| Time | Five seconds for each request |
| CORS | Not built in. Serve the page and API from one origin, or add the headers in your proxy |

See [serving HTTP](security.md#serving-http), [server sockets](security.md#server-sockets) and [sign-in](auth.md).
