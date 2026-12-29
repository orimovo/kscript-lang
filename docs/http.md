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

### Save, and the page follows

`kscript serve` takes over what you save. The page in your browser reloads by itself.

```text
Serving http://127.0.0.1:8000/
Reloads on a save
Reloaded routes/books.kscript in 84 ms
```

| You save | What happens |
| --- | --- |
| Source, `kscript.json` or `.env` | The next request gets the new version. One that runs now ends with the old one |
| A mistake | The version before it still answers. The terminal and a bar in the page name the file and line |
| A setting that is missing or wrong | The same |
| A file of the `--public` folder | The page reloads |
| Another port, package or right | `KS_RESTART`: stop the command and start it again |

A new version starts without the values that [add-ons](language.md#add-ons) kept, and open WebSockets close with 1012 so that their pages connect again. `--open-browser` opens the address in your browser once the site listens; it is for development. `--no-reload` or `--locked` keeps the version that started. So do production, `--listen-public` and every built program. Without a terminal, pass `--dev`. All rules: [security](security.md#serving-http).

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

In a query, `?draft` is the same as `?draft=`: the value is empty.

### Fields a client may leave out

A field of the struct with a default may be left out, as in a typed literal.

```kscript
struct NewMember { name: string, role: string = "member", note: string? = "" }
```

| Sent | `role` |
| --- | --- |
| `{"name":"Ann"}`, or a form with only `name` | `member` |
| `{"name":"Ann","role":"admin"}` | `admin` |
| `{"name":"Ann","role":null}` | 422 |

- A form sends nothing for a box without a tick or a list without a choice. There they stay `false` and `[]`, whatever the default.
- A struct with a `private set` field does not take a body this way, default or not: it answers 422.
- A client still sends the fields of a struct inside another, and of a body read through a [mapping](#json-with-other-names).

### The address of a request

| Write | For `GET /books/7?page=2` |
| --- | --- |
| `request.path` | `/books/7` |
| `request->target()` | `/books/7?page=2` |
| `request->url()` | `https://shop.example/books/7?page=2`. The client wrote the host, so trust it no more than the request |
| `request.route` | `/books/:id` |
| `routes.current(request)` | The name of that route, such as `book`, or null |

These, `routes.back`, the signed links and the cookies for one visit below need the libraries after `catalog/755.1`.

### JSON with other names

A webhook has its own names, often in nested objects. Say once where each field comes from, and the handler keeps a struct of your own.

```kscript service
import "kscript/routes" as routes

struct Repo { name: string, stars: int, login: string }
json RepoApi for Repo {
    stars: "stargazers_count"
    login: "owner.login"
}

fn store(repo: Repo): string => "{repo.login} has {repo.stars} stars"

routes {
    post("/repos", store)->reads(RepoApi)
}
```

A wrong body answers 422 under the names that were sent, such as `owner.login`. See [JSON mappings](language.md#json-mappings).

`->reads([RepoApi])` takes a list, for a handler with `repos: list<Repo>`. A problem names the item too, such as `[1].owner.login`. It needs the next library catalogue.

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

`routes.text(body, type: "text/calendar; charset=utf-8")` sets another type, for `html` and `json` too. A status is any number from 200 to 599. `addCookie` adds a typed cookie.

`withHeader` sets any header, such as `X-Trace`. The server keeps the ones that it writes itself, such as `Content-Length`, and `Access-Control-*`, which comes from [`corsOrigins`](#answer-a-page-of-another-site). A looser cache or security policy must be [in kscript.json](security.md#loosening-http-defaults).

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

### Files of your site

```sh
kscript serve --public public
```

`public/css/site.css` is now `/css/site.css`, with no route. Write `/css/site.css` in the page.

⚠️ This stops when your program has a files route of its own. If any of its files names `routes.files`, the type `routes.Files` or `http.serveFile`, then only your routes send files. A file behind a guard has no second address. A file that is also below the `--read` folder never has an address of its own, so give `--read` another folder. When `--read` holds the whole `--public` folder, as in `--read . --public public`, a server says so as it starts:

```text
Public files are not sent without a route, because --read holds the --public folder. Give --read another folder public="/site/public" read="/site"
```

| | |
| --- | --- |
| Names | As they are on the disk, such as `Über uns.pdf` or `Logo@2x.png`. One that starts with a dot is never sent |
| A route with the same path | The route answers |
| Again | The browser asks with `ETag` and gets 304 while nothing changed |
| Parts | `Range` works, so a player can jump in a film. Up to 16 MiB with a digest, larger files without one |
| Types | Pages, styles, scripts, pictures, fonts, sound, video, PDF, data and zip. Anything else is 404, and your terminal says so while you develop |

A built program has the same flag.

### Files of other servers

```kscript service
import "kscript/client" as client

let picture = client.getBytes("https://images.example.org/cat.png")
if picture.ok { echo picture.body.length }

let film = client.download("https://media.example.org/film.mp4", "film.mp4", timeout: 10m, maxBytes: 2000000000)
echo film.ok ? film.sha256 : film.code
```

`download` writes straight into the `--write` folder. It also needs `"write": true` beside `"service": true` on `kscript/client` in `kscript.json`. In a request the five seconds of the request end it, so download large files in a [job](queues.md).

### A route that takes longer

A request has five seconds. A route that needs more says so, up to 15 minutes.

```kscript next
import "kscript/routes" as routes

fn build(): string => "done"

routes {
    post("/report", build)->timeout(30s)
}
```

| Rule | |
| --- | --- |
| The time | Written out, such as `30s` or `2m`. It counts from the start of the request. Guards still run inside the first five seconds |
| Steps | 10,000,000 for each second of the time: 300,000,000 for `30s` ([limits](security.md#serving-http)) |
| The request | The longer time counts once all of the request is in. A body over 1 MiB comes in only when the handler takes its file: the request then begins again, and the time counts from there. A request that asks for an upgrade keeps 5 seconds |
| Workers | Such a program serves with 2 workers or more and says so as it starts. `--workers 1` is refused. It follows the [rules of more than one worker](security.md#serving-http) |
| Room | Long requests never take the last worker. With none left, the next one gets 503 with `Retry-After` |
| A visitor who leaves | The request ends and its worker is free again. A client that closes its side of the connection counts as gone |
| Who writes it | Only the application's own files, on `kscript/routes`. In a package it is a build error. Another block library's `modifyTimeout` gives no request more time |
| For each visitor | A long request holds its place among that address's connections until it ends |
| Restart | Restart `serve` after adding the first `->timeout`: until then there is one worker, and the route answers 503 |

`client.get` in a page still gives no more than five seconds.

### Wait for a slow server

A script or a job waits as long as you say, up to 15 minutes.

```kscript next
import "kscript/client" as client

let report = client.get("https://api.example.org/report", timeout: 2m)
if report.ok => echo report.body
```

A page has five seconds. Start the request in one page and read the answer in a later one.

```kscript next
import "kscript/client" as client
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/web" as web

fn begin(): string => client.start(http.Method.GET, "https://api.example.org/report", timeout: 5m)
fn read(task: client.Task): web.Response {
    let answer = client.result(task)
    if answer == null => return routes.text("Not yet", http.accepted)
    return routes.text(answer.body)
}

routes {
    post("/report", begin)
    get("/report/:task", read)
}
```

| Rule | |
| --- | --- |
| Time | `timeout:` up to 15 minutes. In a page `client.get(.., timeout: 30s)` throws `ClientError` before anything is sent |
| The answer | Any worker can read it for an hour, and for a minute after the first time |
| Sent once | Never again on its own. If the service ended meanwhile, the code is `lost` |
| At once | 8 for each worker, then `busy` |
| ⚠️ The task | 64 random characters. Whoever has it can read the answer |

An answer in memory has up to 896 KiB with `maxBytes: 917504`. Use `download` for more.

## Named routes and redirects

`->name(word)` names a route. `routes.url(word, id: 7)` builds its path and `routes.redirect(word, id: 7)` redirects to it. Values are percent-encoded. An unknown name fails the check.

For a redirect to another site, use `routes.external("https://...")`. List that origin under `http.redirectOrigins` in `kscript.json`.

`routes.back(request, start)` redirects to the page that the person came from, when it is a page of this site. Otherwise it goes to the route `start`, so a `Referer` of another site sends nobody there.

## Links that cannot be changed

A signed link opens without a sign-in, such as a download in a mail. A change to any character makes it invalid. It needs [kscript/crypto](https://kscript.orimovo.co.uk/docs/lib/crypto/).

```kscript next
import "kscript/crypto" as crypto
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/settings" as settings

settings App { linkKey: hidden string }

fn key(): string => App.linkKey->reveal()
fn signed(request: http.Request): bool => crypto.validLink(request->target(), key())
fn invoice(id: int): string => "invoice {id}"
fn mine(): string => crypto.signLink(routes.url(invoicePage, id: 7), key(), expires: 1d)

routes {
    get("/invoices/:id", invoice)->use(signed)->name(invoicePage)
    get("/link", mine)
}
```

| Rule | |
| --- | --- |
| The key | At least 32 characters, such as the text of `crypto.randomToken()`. A new key ends every link |
| `expires:` | Left out, the link works for as long as the key does |
| What is signed | The path and the query, not the host or the method. Put `use:` on a `get` route |
| ⚠️ Whoever has the link | Can open it, so do not log it |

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

### See what failed

While you develop, the page of an unexpected error shows the error, its message, the lines around it and each call. There is no such page in production, with `--locked` or in a built program.

⚠️ Never run a development server behind a proxy. To the server a proxy on the same computer can look like you, and then its visitors would see your source. Put a built program there, or start with `--locked`.

A site in use writes one line for each request that fails with 500 or more:

```json
{"time":"2026-12-24T09:12:03.120Z","level":"error","message":"request failed","logger":"http","method":"GET","route":"/books/:id","status":500,"error":"KS_INDEX","at":"books.kscript:7","calls":["main.kscript:4"],"ms":3}
```

At a terminal it is one line of text. [Read the log of a server](debugging.md#read-the-log-of-a-server).

| Field | Is |
| --- | --- |
| `route` | The pattern and not the address, which may hold a name or a token |
| `error`, `at`, `calls` | The type, the place and up to 8 callers |
| Never there | The message, the address, headers and the body. While you develop, `path` and `message_` are there too |

A visitor who leaves before the answer is not a failed request. Only a failure of your own program still gets its line.

`"http": {"log": "requests"}` in `kscript.json` adds a `request answered` line at level `info` for every other request.

`web.refuse("title", "That title is taken")` ends a handler with 422 and names the field. The client gets your words in the JSON, or the person gets [the form back](web.md#show-a-refused-form-again).

## Ask the database about a form

`->asks(budget)` lets the declared type of the body ask a model: is this email free, does this team exist. The client gets those problems together with all others.

```kscript next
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
    // One visitor first, then everyone together.
    return shared.take("asks:{request.visitor}", limit: 20, per: 1m).allowed and shared.take("asks", limit: 600, per: 1m).allowed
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

## Remember a visitor

[kscript/session](https://kscript.orimovo.co.uk/docs/lib/session/) keeps values for a visitor who is not signed in, such as a basket.

```kscript next
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/session" as session

struct Cart { books: list<int> }

fn cart(request: http.Request): Cart => session.get(request, "cart") ?? {books: []}
fn show(request: http.Request): string => "{cart(request).books.length} books"
fn add(request: http.Request, id: int): routes.Redirect {
    session.put(request, "cart", {books: cart(request).books->push(id)})
    return routes.redirect(cartPage)
}

routes {
    get("/cart", show)->name(cartPage)
    post("/cart/:id", add)
}
```

It needs `"service": true` for the package and `--service` with [kscript-services](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md). For a cookie of your own, call `http.addCookie({name: "theme", value: "dark", maxAge: 86400})` anywhere before the answer, and read it with `http.cookie(request, "theme")`.

| Cookie | |
| --- | --- |
| Without `maxAge:` | The browser forgets it when it closes |
| `maxAge: 0` | The browser deletes it, when `path:` and `domain:` are those it was set with |
| `path: "/widget"` | The browser sends it only below that path. `/` without it |
| ⚠️ `sameSite: http.SameSite.None` | The browser sends this cookie with requests from any site, for a widget inside another site. It stays `Secure`, a sign-in cookie never takes it, and [forms of other sites](#forms-of-other-sites) are still refused |
| Text as the value | Spaces, `;` and letters such as `é` are sent as `%XX`, and `http.cookie` gives the text back. A line break is a 500 |

## Answers that a browser keeps

Let a browser keep an answer, and it asks next time whether it has changed. An answer that has not is sent as `304` without its body.

```kscript service
import "kscript/routes" as routes
import "kscript/web" as web

fn prices(): web.Response => routes.text("tea 2")->withHeader("Cache-Control", "private, no-cache")

routes { get("/prices", prices) }
```

```json
{"http": {"cacheControl": ["private, no-cache"]}}
```

It holds for a `GET` or `HEAD` that answers 200 with any `Cache-Control` but `no-store`, which is what every answer has unless you say otherwise. The handler still runs.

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

### Send people to the sign-in page

`to:` names the page that a refused browser goes to.

```kscript next
import "kscript/auth" as auth
import "kscript/http" as http
import "kscript/routes" as routes

fn signIn(): string => "The form"
fn enter(request: http.Request): routes.Redirect => routes.next(request, home)
fn account(user: auth.User): string => user.name

routes {
    get("/", signIn)->name(home)
    get("/sign-in", signIn)->use(auth.guest, to: account)
    post("/sign-in", enter)
    group("/account", use: auth.member, to: signIn) {
        get("/", account)
    }
}
```

| Who asks | Answer |
| --- | --- |
| A browser that opens `/account?tab=2` | 303 to `/sign-in?next=%2Faccount%3Ftab%3D2` |
| A program, a form or a script | 401 |
| A signed-in browser that opens `/sign-in?next=%2Faccount` | 303 to `/account`. Without `next` it goes to the page of `to:` |
| A browser that follows a link from another site, such as webmail | The page opens once more by itself, because `auth.member` does not count a cookie on the first visit |

`routes.next(request, home)` is where to go after signing in. It takes `next` only when that is a path of your own site.

## Change every answer

`after:` names a function that gets each answer before it goes out.

```kscript next
import "kscript/http" as http
import "kscript/routes" as routes
import "kscript/web" as web

fn stamped(request: http.Request, answer: web.Response): web.Response {
    return answer->withHeader("X-Served-By", "books")
}
fn books(): string => "Dune"

routes(after: stamped) {
    get("/books", books)
}
```

| Where | Sees |
| --- | --- |
| `->after(f)` on a route | This route |
| `group("/api", after: f)` | Its routes, also when a guard refused |
| `routes("routes/api.kscript", after: f)` in `bootstrap` | The routes of that file |
| `routes(after: f) { }` or `bootstrap(after: f) { }` | Everything, also 404 and 405 |

- `after: [first, second]` takes several. Inner ones run first.
- The message of an error that is not `exposed` is not in `answer`.
- If the function throws, the answer is a bare 500.
- `bootstrap(use: guard, to: page) { }` puts a guard before all routes of the listed files.

## The same headers on every answer

```json
{
  "http": {
    "headers": {
      "Content-Security-Policy": "default-src 'self'",
      "Strict-Transport-Security": "max-age=31536000"
    }
  }
}
```

They come with pages, files, 404 and errors. `Content-Security-Policy` comes with pages only. A header that a handler sets itself wins. Keep `Cache-Control` out of this list when a page is for one visitor: a shared cache would hand it to others. ⚠️ Without a `Content-Security-Policy` a page blocks its own stylesheets, pictures and scripts. `default-src 'self'` allows those of your site.

The line also replaces the policy of a page with [live components](components.md), whose script must load from your site and send requests to it. A server with live components says so as it starts when your line stops that, or may:

```text
The Content-Security-Policy of kscript.json stops live components: it must allow script-src 'self' and connect-src 'self' setting=http.headers script=stops connect=allowed
```

| `script`, `connect` | Is |
| --- | --- |
| `allowed` | The policy allows it |
| `stops` | The browser refuses it |
| `may` | It depends on the address of your site or on the browser, as with `https://example.com` |

## Answer a page of another site

Browsers keep other sites away from your answers. Name the sites that may read them, and KScript also answers the `OPTIONS` questions of a browser.

```json
{
  "http": {
    "corsOrigins": ["https://app.example.com", "http://localhost:5173"],
    "corsPaths": ["/api"],
    "corsHeaders": ["X-Trace"]
  }
}
```

| Key | Meaning | Without it |
| --- | --- | --- |
| `corsOrigins` | Sites that may read your answers. `["*"]` is every site, without cookies | None |
| `corsPaths` | Only below these paths | Every path |
| `corsHeaders` | More headers that a page may send | `Authorization` and `Content-Type` |
| `corsCredentials` | `true` lets those sites send cookies | No cookies. A change that arrives with one is 403 |

- An origin of this computer counts only while you develop.
- ⚠️ `corsCredentials` is for a subdomain of your own site. A browser never sends a `SameSite=Lax` or `Strict` cookie from another site. Such a site sends `Authorization: Bearer ..` instead.

### Forms of other sites

A page of another site cannot change anything here. A `POST`, `PUT`, `PATCH` or `DELETE` that a browser sends from there answers 403 before your guards run. The sites of `corsOrigins` may, with a cookie only under `corsCredentials`, and so may programs that are no browser. For an address that other sites must post to, such as a sign-in answer, write `group("/hook", anySite: true) { .. }` and check the message yourself.

## Behind a proxy

```sh
./shop --serve                 # 127.0.0.1:8080; --help and no words say what it needs
./shop --serve --listen 127.0.0.1:8080 --trust-proxy 127.0.0.1
```

| `--trust-proxy` | Believes `X-Forwarded-For` and `X-Forwarded-Proto` of |
| --- | --- |
| `127.0.0.1` or `10.0.0.0/8` | A proxy at this address. Repeat it for more, up to 16 |
| `env:PROXY_SECRET` | A proxy that sends the value of this variable as `X-Proxy-Secret` |

| Then | Is |
| --- | --- |
| `request.ip` | The address of the visitor |
| `request.scheme` | `https` when the visitor used it |
| `request->origin()` | `https://shop.example`, from the scheme and `Host` |
| `request.visitor` | What to count a visitor by: the address, or the /64 of an IPv6 one |

Without the flag these headers count for nothing, because anybody can write them. `request.ip` is then the address of the connection.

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
| Request | 896 KB of body. A form for a struct is at most 8,192 characters, not counting its files |
| A larger form | `"http": {"formLimit": "64KB"}` holds up to that in its texts, and up to 896 KB |
| A client that asks first | `Expect: 100-continue`, as curl sends before a large body, is answered by the server |
| A body without its length | A plain `Transfer-Encoding: chunked` is read, up to 1 MiB and within the same limits. With a `Content-Length`, a second or another encoding, extensions or trailers it answers 400 |
| A smaller body | `"http": {"bodyLimit": "64KB"}` for the whole site, or `->bodyLimit(4096)` for one route. Larger is 413 |
| Files in a form | At most what their types allow, up to 1 GiB, or `"uploadLimit": "20MB"`. Over 1 MiB needs `--write` |
| More than 896 KB of JSON | Send it as a file of a form. One value of a program holds at most 1 MiB |
| Not text | A body of another type arrives in `request.bytes` |
| Workers | `--workers 1..32`, default 1. Each request starts with fresh state |
| Time | Five seconds for each request, or [more for one route](#a-route-that-takes-longer) |
| Order | Host limits, `OPTIONS` of other sites, the check of other sites, guards from the outside in, `->can`, the body, the handler, `after` from the inside out |
| Other sites | They cannot read or change anything unless `corsOrigins` names them |

See [serving HTTP](security.md#serving-http), [server sockets](processes.md#server-sockets) and [sign-in](auth.md).
