# Packages and extensibility

[Plan](../README.md) · [Security](security.md) · [Native types](native-types.md)

kscript.json may hold `//` and `/* */` comments and a comma after the last entry. A command that would rewrite such a file stops and leaves it, so that no comment is lost.

## Web starter

The [libraries repository](https://github.com/orimovo/kscript-libraries) owns the KScript packages. The [installer](install.md) fetches the latest stable library catalogue. The developer CLI reads it on demand to create a working project offline. Applications use their own dependencies and graph locks.

```sh
kscript make app site --web
cd site
kscript check web.kscript --locked
kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked
```

On main use `kscript serve --port 8080 --read data --locked` for the same server. In a generated API or full-stack project, `kscript serve` works without a file grant. The command finds the project entry, binds only to loopback and prints the actual HTTP URL. For a free port use `--port 0`. See [serving HTTP](security.md#serving-http).

Try `curl http://127.0.0.1:8080/`, `curl -I http://127.0.0.1:8080/health` and `curl -d hello http://127.0.0.1:8080/echo`. With `--serve` the listener stays open between requests. Omit that option to handle a single request. On current main, add `--workers 4` after `--serve` for up to four concurrent handlers. Put `--locked` last. The range is 1 to 32 and the default is one. The [worker tests](../tests/service_workers.rs) keep a client waiting while a second worker handles a failed request and serves the next one. See the [grant and resource limits](security.md#grants-for-library-adapters).

The [entry point](https://github.com/orimovo/kscript-libraries/blob/main/libraries/web.kscript) imports the file and HTTP adapters, calls [the home component](https://github.com/orimovo/kscript-libraries/blob/main/libraries/_components/home.kscript) and replies with HTML. Components are ordinary checked functions. In the [card](https://github.com/orimovo/kscript-libraries/blob/main/libraries/_components/hello-card.kscript), the fenced literal passes text unchanged to the [renderer](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-html/src/index.kscript). Text slots are escaped once. No JavaScript, YAML, XML script interpreter or automatic folder discovery is involved.

````kscript
import "kscript/html" as html

// The fenced literal is passed to the renderer unchanged.
export fn render(name: string): string {
    let card = ```html
<article class="hello-card">
  <h1>Hello, {name}!</h1>
</article>
```
    return html.render(card, {name: name})
}
````

An input of `Jo & <friends>` renders as `Jo &amp; &lt;friends&gt;`. Use trusted templates. The renderer restricts substitutions to text positions. Attribute slots, script tags and style tags are unsupported. Keep application logic and loops in KScript. Dynamic event handlers, live state and automatic component tags remain future work.

## Text routes

With the development CLI and matching catalogue, create a disposable project with `kscript make app ping --api --database none`. In `ping/main.kscript`, replace the generated entry with this example.

```kscript service
import "kscript/routes" as routes

routes {
    get(path: "/ping") { return "pong" }
}
```

From `ping`, run `kscript lock main.kscript` and `kscript serve --locked`. When the manifest gives a package the `listen` right, `kscript FILE` for the manifest `main` does the same as `kscript serve`, provided the entry imports that package directly: the same loopback address and no other grant. Visit [the ping endpoint](http://127.0.0.1:8000/ping). The block receives a request and sends one text response. Literal paths are quoted, exact and case-sensitive. GET also covers HEAD. A missing path returns 404 and a method mismatch returns 405.

In an existing application, run `kscript lib add kscript/routes@rc`. It also installs the packages that routes shares with the application. Review the packages, set `"listen": true` on the application's `kscript/routes` dependency, run `kscript lib get` and refresh the lock. The server still needs a runtime listener. See [the middleware example](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-routes) for `routes(with: middleware, request: request)` when the caller has already received a request.

Handlers run only after selection and a successful guard. Keep work inside the handler. For custom statuses, HTML, JSON or cookies use the lower-level router and HTTP response APIs. See [the health comparison](../examples/compatibility/framework/health/native/main.kscript).

### Grouped routes

With routes 0.1.2 and middleware 0.1.0-rc.2, use [library-defined blocks](blocks.md#library-defined-contracts) to share a prefix and guard. These sample decisions stand in for checks the application makes for the current request.

```kscript fragment
import "kscript/middleware" as gate
import "kscript/routes" as routes

fn input(ctx: routes.Context): string => ctx.params["id"]
fn submit(ctx: routes.Context): string => ctx.request.body

let middleware = gate {
    use(gate.available(true))
    use(gate.throttle(true))
}

routes(middleware) {
    group("/challenge/:id", gate.signedIn(true)) {
        get("/input", input)
        put("/answer", submit)->use(gate.owner(true))
    }
}
```

For `GET /challenge/7/input` the handler receives `"7"`. Only the PUT route checks ownership. Nested groups inherit outer guards. The first rejection on a matching route prevents a later handler from answering the same request. Keep guard expressions free of side effects. First-match ordering applies, so put specific paths before parameterised paths. The [Outcoded fixture](../tests/compatibility/outcoded.test.kscript) retains the lower-level pipeline to test validation, status codes and rejected responses without a listener.

To defer a decision until a route matches, import [the policy file](blocks.md#library-defined-contracts) as `policies` and use `put("/answer", submit)->require(policies.HasAnswer())`. The routes library passes the current request to `allowed` only after earlier guards pass. An empty answer fails the check. The [route example](https://github.com/orimovo/kscript-libraries/tree/main/examples/route-groups) sets the failure status to 422. This is a payload check. Authentication requires a verified identity.

## Build a local library today

With the compiled `kscript` on your PATH, start in an empty directory. Run `kscript make lib acme/math math`. The generated `math/kscript.json` declares a library whose entry point is `math/src/index.kscript`.

```kscript
export fn double(value: int): int => value * 2
```

In the application directory beside `math/`, save this as `kscript.json`.

```json
{"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"}}}
```

`kscript lib add ./math` writes this line for a folder inside the application. It copies nothing and gives the library no right.

Save this as `main.kscript`.

```kscript fragment
import "acme/math" as math
echo math.double(21)
```

```sh
kscript lock main.kscript
kscript tree main.kscript --locked
kscript tree main.kscript --why acme/math
kscript run main.kscript --locked
```

The output field is `42`. Review and commit the lockfile. A run without `--locked` takes an edit of the library and writes the lock. `--locked` stops on the edit. Editing `main.kscript` or other files of the application needs no new lock at all. Keep helpers private by omitting `export`. The compiler loads each reachable module once and binds calls to numeric function IDs before execution. A loop can call an imported function without resolving the package on every iteration. The [performance gate](performance.md) compares imported and local calls.

Only local source packages and relative source imports work today. See the [shop](../examples/shop/main.kscript) for money, named parameters and flags. Read the [lockfile trust boundary](security.md) before using external code.

The `--why` query requires an exact lock even if you omit `--locked`. It walks the verified graph and returns one shortest chain, breaking ties by alias. Results include relative paths, version, local origin, source and manifest SHA-256 digests and effective grants. [Tests](../tests/packages.rs) cover shared dependencies and edits outside the reported chain.

### Give an independently authored library a host operation

The host-enabled developer build can check a new adapter without a compiler release. For example, create a package with `kscript make lib acme/config config`. In `config/src/index.kscript`, export just the operation your application needs.

```kscript fragment
export fn greeting(): string => hostRead("welcome.txt")
```

Give the application this `kscript.json`. A library cannot add permissions to its own manifest.

```json
{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config","host":["read"]}}}
```

The list takes `read`, `write`, `edit`, `ask`, `connect`, `listen`, `exec` and `service` ([what each permits](security.md#third-party-host-operations)). A package that asks questions with `kscript/terminal` needs `ask`.

A `kscript/` package never takes that list. What it may do through a reviewed adapter stands beside its path, and your own packages can have the same.

| Beside `"path"` | The package may |
| --- | --- |
| `"service": true` | Call the [service provider](processes.md#optional-service-processes) |
| `"listen": true` | Take requests and answer them |
| `"write": true` | [Keep files](security.md#files-from-outside) that a visitor or another server sent, below `--write` |
| `"edit": true` | The same over a file that is there, below `--edit` |
| `"handlers": true` | Call functions of the application [with the rights of the application](processes.md#a-librarys-own-program). `kscript/desktop` may without it |

A record library of your own reads rows, so grant it `service`. Without it, [what it returns as `Self`](language.md#declared-fields-only) has to hold a hidden value for each hidden field already, and nothing catches the `KS_HIDDEN` that says otherwise.

The same list delegates [named environment variables](security.md#clock-and-environment), as in `"host":["env:API_KEY"]`. The clock and random bytes need no entry. Adding a name needs `kscript lock` again. Put the value in `.env`, or allow the one of your shell with `--read-env API_KEY`.

In `main.kscript`, write `import "acme/config" as config` and then `echo config.greeting()`.

Place a UTF-8 `welcome.txt` inside a private directory named `messages`. Review the dependency source before generating the lock.

```sh
kscript lock main.kscript
kscript tree main.kscript --why acme/config
kscript run main.kscript --read messages --locked
```

Removing the runtime grant produces `KS_GRANT`. Editing the library makes `--locked` refuse the lock. A run without it takes the edit and keeps the grant, also an edit that `git pull` brought, so run with `--locked` wherever code must be what was reviewed. The adapter could read **any permitted file** under the granted root, so keep unrelated files elsewhere. See [operation scope](security.md#third-party-host-operations) and [the regression suite](../tests/package_authority.rs).

## A package from git

**Agreed (29 December).** The user decided that `lib add` installs from any git repository, by its address or, once the repository is listed, by the package's name. It installs a package and everything it needs only when all of it fits. This replaces the GitHub shorthand `lib add acme/slugs@...`: without a listed repository you give the full address.

### What you type

| Command | Meaning |
| --- | --- |
| `kscript lib repo add URL [--global]` | Lists a repository, in `repositories` of the project's `kscript.json`, or with `--global` in that of this computer, which also [allows its server](#which-servers-are-contacted) |
| `kscript lib repo list [--global]`, `kscript lib repo remove URL [--global]` | Shows and takes out |
| `kscript lib add acme/slugs[@VERSION]` | The package of that name in the listed repositories. Two repositories that have it are refused: give the address |
| `kscript lib add URL[@VERSION]` | The one package of the repository |
| `kscript lib add URL#slugs[@VERSION]` | One package of a repository that has several |

`URL` is `https://host/path` or `ssh://[user@]host/path`, with no password in it. `VERSION` is what names one commit: nothing or `latest` (the newest stable version tag), `1`, `1.2`, `1.2.0`, a tag, or 40 characters of a commit. A branch is never followed.

### A repository

| Layout | Version tags |
| --- | --- |
| One package: `kscript.json` at the root | `v1.2.0` or `1.2.0` |
| Several: each in a folder of the root, with its own `kscript.json` | `slugs/v1.2.0` for the folder `slugs` |

A package is called what its `kscript.json` says, `owner/name`. `kscript` and names that read like it stay ours.

### What a package needs

A package names what it needs in `dependencies`: `{"shared": true}` for a `kscript/` library, and for one from git also where it is and which versions fit:

```text
"acme/text": { "shared": true, "git": "https://example.com/acme/text", "version": "^1.2" }
```

The whole graph is resolved and checked before a file of the project changes. One project has one version of a name: the newest that every package naming it accepts and that this KScript can load. A choice is not taken back to try an older one of another package; give `@VERSION` to choose yourself. Refused, with the chain of names that leads there: a `kscript` range that this version does not meet, ranges that no version satisfies, a cycle, one name from two addresses, a name that the project has from elsewhere, and a package that does not compile. Each package gets its own line, so you see all of them.

A package is added, moved and brought back by the address in its line alone. A line without `git` is the repository of the same name on GitHub.

### The line

```text
"acme/slugs": {"git": "https://example.com/acme/tools", "dir": "slugs", "version": "1.2.0", "commit": "<40 hex>", "sha256": "<64 hex>"}
```

The line pins the address, the commit and the digest. `lib update` moves it to the newest version that fits, only while it holds no right and the folder is as it was added, and brings back a folder that is gone from the pinned commit. `lib remove` and `lib why` work as for every package. A package is only fetched from the address of its line or of what named it, never from another listed repository instead.

### Which servers are contacted

**github.com is allowed from the start**, over `https` and `ssh` on their usual ports: a project's list, a line and a package may all name it. That means a package can make KScript contact github.com with your sign-in, and a sign-in helper that answers every server gives github.com that answer too. It is that host exactly: not `www.github.com`, `gist.github.com` or `ssh.github.com`, and no other port.

Every other server is contacted only when you named it: in the address of the command, or in the list of your computer, `lib repo add URL --global`. A server is its `https` or `ssh`, host and port, whatever user the address names. What a project lists or locks does not name one, because a project can come from anywhere. `lib repo add URL` without `--global` writes to the project, so it does not name the server for later commands. When `lib add` with an address that you typed succeeds, that address is put in the list of your computer, and the command says so in one line, so `lib update` and restoring a folder work afterwards. Only the typed one: never one that a package needed or a project lists, and nothing when the command fails or is refused. `lib repo remove URL --global` takes it out. If the list cannot be written, as when it holds comments, the add still succeeds and says how to list the server yourself. On another computer, or for a server that only a line names, list it once. A package that needs a package from another server is refused. So is a redirect, also from github.com: give a renamed repository's new address. Nothing is sent to the server, nothing changes, and the message names the package that asks and the command that allows it.

### Running git

`git` must be installed. KScript fetches into an empty repository of its own and reads the files of one commit from it. Nothing is checked out, so no hook, filter or submodule runs and no link is followed: a link or submodule where a file of the package should be is refused. Only `https` and `ssh` are allowed, also after your own `url.*.insteadOf`. A redirect is not followed, so give the address that the server answers at. ssh runs with `BatchMode=yes`, without agent, port or shared-connection forwarding, also with your own ssh command: load a key that has a passphrase into your agent first, and connect to a new host once with ssh. PuTTY's `plink` gets `-batch -a -x` instead. One command has 5 minutes for everything that it reads, and each repository 64 MiB. What runs out of time is ended with all that it started. Sign-in is git's own: its credential helpers and your SSH keys. KScript stores none and prints none.

The package gets no right: read the code, then write the rights beside the line yourself. The digest is of the first download, so it says that the bytes stayed the same and nothing about who wrote them. A server can give a commit of a fork under the name of the repository it was forked from, so take the commit from a place that you trust, such as a release of the author. Moving a line replaces the `LICENSE` of the folder, also one that you changed. Commit the folder with the project. A tag that now names another commit than a line of the same version is `KS_LOCK_DRIFT`. With rights on a line, remove it, add the new version, read the code and write them again.

| Rule | Detail |
| --- | --- |
| Name | The `name` of its `kscript.json`, `owner/package`: lower-case letters, digits and hyphens; at most 39 and 100 |
| Refused names | `kscript`, names that start with it or read like it, and `con`, `nul` and the other Windows device names as the account |
| Folder | `libraries/acme.slugs`, committed with the project. A dot, so no two names share a folder |
| `sha256` | Of the hex SHA-256 of `kscript.json` followed by the code digest: that of the entry, or with `parts` that of the hex digests of the entry and each part. Lower-case. `LICENSE` and any other file are not covered: the compiler reads none of them |
| `commit` | What `lib update` fetches to bring back a folder that is gone |
| Another byte or version | `KS_LOCK_DRIFT` |
| Rights | Only those beside the line. A call into a package that has a right needs that right too |
| It may hold | Its entry and `parts`, and `{"shared": true}` packages that are `kscript/` ones or from git |
| It may not | Add `commands` or `folders`, bring a copy of a package, find blocks of the project, import another file beside it, or share the project's own libraries |

`kscript fmt`, `check --fix` and the editor do not rewrite the folder, and its tests are not the project's. Without its line the folder is the project's own code, so `kscript lib remove` deletes the locked files with the line, and names a folder that was changed or holds more. Cases: [`src/modules/publisher/tests.rs`](../src/modules/publisher/tests.rs) and [`tests/publishers.rs`](../tests/publishers.rs).

## Libraries without a path

**In progress.** Agreed 30 December 2026. `lib add` writes such a line, unless the project keeps a `kscript/` library in a folder; `lib vendor --undo` writes it too. ⚠️ `make app --api`, `--fullstack` and `--desktop` and `make auth` write such lines too; `make app --web` and `--issues` write them where this computer's lists name the version of every one, and bring folders where one is missing, so that a project has one form. The releases of kscript-libraries publish a package for each version.

A line of a `kscript/` library may have no `path`: `"pin": {"version": "1.0.0", "digest": "k1:…", "size": 512}`.

| Part | Rule |
| --- | --- |
| Package file | `package.kspkg`: line 1 is the publisher's Ed25519 signature over the name, version, digest, size and the SHA-256 of the bytes. The rest is the package in one encoding, see [package_file.rs](../src/package_file.rs) |
| Digest | `k1:` and the SHA-256 of one line for each file: its SHA-256, size and path |
| Damaged in the store | Fetched again where the command may, and moved aside |
| Store | `KSCRIPT_STORE`, an absolute folder, or `~/.kscript/store`. One file for each version. Nothing in it is trusted. Written only where each folder above belongs to root or to you, which some sandboxes do not give for `/`, and where the temporary folder can be written. Otherwise the checked bytes come from memory |
| Copy in the project | `.kscript/libraries/<slug>/<version>/`, filled from the store. A cache: a copy that differs from its pin is replaced, with one line |
| Every load | The bytes must match the pin, and the publisher must vouch for them. The compiler gets the bytes that were checked. A link on the way is refused, and no line with `path` points into `.kscript/libraries` |
| Lock | Its files are named `store:NAME/FILE`, with digest and size. Only a lock that holds one has `schemaVersion` 4 |
| Missing | Only `run`, `serve`, `check`, `build`, `test`, `deploy`, `lock`, `tree`, `env`, `worker`, `schedule`, `lib get` and `lib vendor` download what the computer lacks, after one line on stderr. The editor, the assistant server, the debugger and a reload never do. `--offline` forbids the network for one command, `lib get` too. A network that says nothing ends a try after 10 seconds without a connection, and after its failure no other library is asked for |
| Where from | The releases of kscript-libraries over HTTPS, one address for each name and version. No project or setting gives another. A proxy is taken from `https_proxy`, `no_proxy`, `SSL_CERT_FILE` and `CURL_CA_BUNDLE` |
| `kscript lib get` | Fetches every such line, of the tests too, and the newest signed lists. `--locked` changes no file of the project, and fails as a run would, such as for a withdrawn version |
| A computer without the lists | A command that may download fetches the signed lists first, with the checks of `lib get`, after one line on stderr, also with `--locked`. Without them it stops with `KS_CATALOG`. It never looks for newer ones than it has: that is `lib update` and `kscript update`. `--offline` forbids this too, and after a try that failed the command asks no more. The production command fetches nothing |
| Nothing there | `KS_LIBRARY_MISSING` names every library that could not be had |
| Withdrawals | Loaded only while the newest accepted release names the withdrawn versions, also when it names none. Otherwise `KS_CATALOG` |

A KScript that was built without the publisher's key takes no such line. 

⚠️ **Production runs built programs and vendored sources, and never fetches.** The production command has no code that checks a publisher, so it refuses a line without `path`. On a server or in a Docker image, run a program that `kscript build` made, which carries its code, or give the project its libraries in folders with `kscript lib vendor` of the developer CLI (planned). `lib vendor` needs no network where the store has the libraries.

### In CI and in a container

The store is one folder, so a cache keeps it. No step asks `api.github.com`.

```yaml
env:
  KSCRIPT_STORE: /tmp/kscript-store
steps:
  - uses: actions/cache@v4
    with:
      path: /tmp/kscript-store
      key: kscript-${{ hashFiles('kscript.json', 'kscript.lock') }}
  - run: kscript lib get --locked
```

```dockerfile
ENV KSCRIPT_STORE=/opt/kscript-store
COPY kscript.json kscript.lock ./
RUN kscript lib get --locked
COPY . .
RUN kscript build main.kscript --out app --locked
```

A cached layer of `lib get` keeps the lists of the day it was made, so a build in it does not learn of a later withdrawal. Build without the cache to take the newest ones.

### Which command for what

| To | Run |
| --- | --- |
| Get what `kscript.json` pins, in a fresh checkout | `kscript lib get` |
| Move the libraries of a project up | `kscript lib update` |
| Get a newer `kscript` itself | `kscript update` |
| Commit the libraries with the project | `kscript lib vendor`, and `--undo` to take them out again |

```yaml
# A build: the pinned bytes, and no file of the project changes.
- run: kscript lib get --locked
- run: kscript build main.kscript --out app --locked

# A daily bump, which a later step proposes as a change.
- run: kscript lib update
- run: kscript check main.kscript --locked
```

### Keep a library in the project

`kscript lib vendor [PACKAGE...]` writes libraries of lines without `path` into `libraries/`, as `lib add` writes one, to commit with the project. Without names it moves every one. One project may have both kinds. A production build needs every library in the project.

| Command | Does |
| --- | --- |
| `lib vendor` | Writes the checked files, gives the line its `path` and pin, keeps the rest of the line, and renews the locks. Adds `libraries/** -text` to `.gitattributes`, so that git changes no line end. A project without `kscript.libs.lock` gets none |
| `lib vendor --undo [PACKAGE...]` | Takes a library out of `libraries/` again, and the folder too when nothing is left in it. ⚠️ When the folder `libraries/` goes, its `.gitattributes` line goes too, and the file if nothing else is in it, even one that was there empty. A `--undo` that is killed right at its end can leave the line, and a new `kscript.libs.lock`. Both are harmless and yours to delete. Only a first-party version whose files the publisher has a package of, which is on the computer afterwards |
| A folder of your own | Never written over: `KS_PACKAGE_CONFLICT` |
| A changed copy | `--undo` changes nothing and names the files. The line pins the code as one, so each code file is named where one changed. `--discard-changes` with `--undo` and the names throws them away and keeps the version of the line |
| `lib list` | `where` is `project` or `downloaded`, and `changed` says whether a copy in the project differs from its pin |
| Stopped halfway | The next `lib` command ends the change or takes it back, as for `lib add` |
| The network | `lib vendor` and `--undo` take the newest signed lists first, so both work on a computer that never ran `lib get` |

The reply names what moved, what stays where it was, the locks, and why each other name was skipped.

The line in `.gitattributes` covers the libraries only. A checkout that changes the line ends of `kscript.json` reports `KS_LOCK_DRIFT`, with or without libraries, because a lock pins its bytes.

## Settings of a desktop app

`app` in the `kscript.json` of an application holds the name, version, id, icon, files and rights of a [packaged app](desktop.md#make-an-app-to-open-with-a-double-click). A library cannot have it. The command checks only that it is an object: the window program knows its settings and says which one is wrong.

## Files inside a program

`build` in the `kscript.json` of an application holds `files`, the [files that a built program carries](security.md#files-inside-a-built-program). A library cannot have it.

## Commands that are there with a package

Some commands of `kscript` need a package. `kscript help`, `context --json` and `help --json` name them only when the project selects the package or a user-wide tool declares it. `kscript help COMMAND` without it says which package to add.

| Command | Package |
| --- | --- |
| `mcp` | `kscript/mcp` |
| `schedule` | `kscript/schedule` |
| `worker` | `kscript/queue` |
| `ide` | `kscript/ide`, listed with the library commands |

The package declares its line of the menu in its own manifest:

```json
{ "menu": { "schedule": { "summary": "Run the scheduled tasks of schedule.kscript", "group": "Development" } } }
```

| Key | Rule |
| --- | --- |
| Name | The command. Entries for other names are ignored |
| `summary` | Up to 60 characters, on one line. Control and direction characters are left out. The package name follows it |
| `group` | `Developer tools` (without one), `Development`, `Libraries` or `Inspect` |

A package without an entry has its command listed with the package's name, so a catalogue that declares none still works.

## Bundles

A bundle is a library that only lists packages, for a setup that changes without a new KScript release.

```json
{ "name": "kscript/dev", "kind": "library", "version": "0.1.0",
  "exports": { ".": "src/index.kscript" },
  "dependencies": { "kscript/fmt": { "shared": true }, "kscript/test": { "shared": true } },
  "bundle": { "labels": ["dev", "local", "ci"] } }
```

| | What happens |
| --- | --- |
| `kscript lib add kscript/dev` | Declares the bundle, with its `labels`, then adds each listed package as `lib add` would alone. The reply lists them in `members` |
| With `--global` | The same for what a person can have without a project. The others are in `skipped` |
| `kscript/ide` or `kscript/chrome` is listed | It is registered user-wide, also by a `lib add` for a project |
| Rights | None. `--allow` is refused: add the package that needs one by name. `needs` lists them |
| A failure | The packages added before it stay, and the error lists them in `added`. Run `kscript lib add BUNDLE` again. An update that fails at this step also lists in `updated` what moved already |
| `kscript lib update [--global]` | Moves the bundle, adds what it lists now, and names with `reason` `dropped` what it lists no more. Nothing is removed |
| `kscript lib remove` | Takes out the bundle or a listed package, each alone |

A package that you removed yourself stays removed until a new version of the bundle lists it again for the first time.

A bundle of your own is added from its folder, `kscript lib add ./FOLDER`. Every bundle lists other packages by their plain `kscript/NAME` with `{"shared": true}` and nothing else, so no folder, address or version can be listed.

## Choose libraries by label

### Inspect installed libraries

Run `kscript lib list` (or `kscript lib ls`) at the project root. It reads direct declarations and the current selection. A package excluded by a label is shown as omitted. `kscript lib list --global` shows user-wide declarations and installed command snapshots, including the IDE. The inventory excludes catalogue entries that have never been added. Use `kscript tree main.kscript` to follow imports.

Neither list command creates a directory, modifies a lock or executes a command. Append `--json` to read `result.libraries` in a script. The [inventory test](../tests/commands.rs) checks that listing cannot restore omitted tools or expose stored command source.

### Add, remove and explain a library

| Command | What it does |
| --- | --- |
| `kscript lib add PACKAGE` | Installs the package and every shared package it declares, all or nothing. A package you already have is never changed: it is listed as kept. A copy whose folder is gone comes back as `kscript.json` pins it. Prints what still needs your permission and grants nothing. `commands` lists those of every package that came. A package with a command name that `lib add` refuses is refused also when another one brings it |
| `kscript lib add ./FOLDER` | Takes a library of your own, inside the project, by its path. It stays where it is and gets no right |
| `kscript lib add PACKAGE --allow service` | Also gives the rights you type (`service`, `listen`, `write`, `edit`, with commas between them) to the packages that ask for them, and prints which. A right that none of them asks for is refused |
| `kscript lib update [PACKAGE...]` | [Moves libraries up](#move-libraries-up) to the newest signed list. With `--global`, [your user-wide tools](#your-user-wide-tools) |
| `kscript lib remove PACKAGE...` | Removes the declaration, the pin and the folder. A package from git takes its `LICENSE` with it. A folder that was changed or is broken is left and named. Refused with `KS_PACKAGE_CONFLICT` while another installed library needs the package. Prints the grants that went with it and the packages nothing needs any more |
| `kscript lib repo add\|list\|remove` | The [repositories](#a-package-from-git) whose packages `lib add` finds by name |
| `kscript lib why PACKAGE` | Version, grants, the libraries that need it and the [bundles](#decision-one-import-for-several-libraries) that offer it |

After a change to a grant in `kscript.json`, run `kscript lib get` and `kscript lock FILE`.

In a fresh copy of a project without `libraries/`, `kscript lib update` puts them all back at once: at the versions that `kscript.json` pins, or newer ones where the list has them. A command that needs a library whose folder is not there fails with `KS_LIBRARY_MISSING`, which names every such library and that command. A library of your own comes back from git.

A copy that your project keeps can be too old for a new library. Then `lib add` changes nothing, shows what does not compile, and names the command that helps: `kscript lib update kscript/sql`.

### Move libraries up

```
$ kscript lib update --dry-run
  kscript/orm                  0.1.0-rc.18 -> 0.1.0-rc.20
  kscript/html                 kept: you changed this folder, and nothing newer goes there

Nothing was changed.

$ kscript lib update
```

| Rule | Detail |
| --- | --- |
| What it writes apart from the project | The store and `.kscript/libraries`, which also `--dry-run` and a refused update may fill |
| Withdrawn versions | Never taken, from the list or from the installed release |
| Where the versions come from | ⚠️ The newest signed list, which the command fetches with the checks of `kscript update`: signature, never older than the one this computer took, and the minimum. `kscript update` is for the tool, `lib update` for the project: it fetches no services and no editor extension |
| No network, or `--offline` | The newest list this computer has taken is used, and one line names it. A version that only the network has stays where it is, with `reason` `download` |
| A version that needs a newer KScript | Stays, `reason` `kscript`. Run `kscript update`, then update again |
| A line without `path` | Gets the new `version`, `digest` and `size`, and the package goes into the [store](#libraries-without-a-path). No folder appears in the project |
| What it changes | Each `kscript/` line in the form it has: a pin without `path`, or a pin and a folder that holds exactly what it was installed with. A version goes up, never down. `elsewhere` is only a `path` you chose |
| Copies that `kscript make app` made | The same, though they have no pin: while a copy holds exactly the bytes of a release. It gets a pin, and stays where it is |
| Shared packages that are new | Come along, and are listed |
| Commands that are new | `commands` in the reply lists them |
| A command that changes its form, such as one that now runs as a program | One that was added by itself stays as it was, with `reason` `right` or `command`, and the others move. Name it, and the command is refused and changes nothing |
| One library that needs a newer other one | `KS_PACKAGE_CONFLICT` with the whole command, such as `kscript lib update kscript/orm kscript/sql`. Nothing changes |
| Labels and rights | Stay. A right that a new version asks for is listed and not given |
| A folder you changed, with nothing newer | Stays. Name it, and the command is refused and changes nothing |
| A folder you changed, with a newer release | The whole update stops and names it. Move it elsewhere and update again, or name only other libraries |
| A copy without a pin that you changed | Its version is not known, so it counts as old: the whole update stops and names it, also when nothing newer goes there |
| Where a new library goes, something of yours is there | The whole update stops and names it. `lib add` and `make` do the same |
| A package of your own | Stays |
| Your program | The main program and each moved library are compiled with the new versions first. If that fails, nothing changes and you see the errors. A library that does not compile alone passes if a program or test that compiles uses it, or if it failed in the same way before. `--anyway` takes the versions, so that you can change your code after it |
| `compiles` in the reply | Also said when nothing moved. `false` when the main program does not compile, or lacks a right. `null` without a main program |
| `kscript.lock` and `kscript.dev.lock` | Both are renewed from the main program, and the development one from the tests too, or neither is. What only another program loads from a moved library is left out until that program runs or is locked. A lock that the project does not have is not made. `locks` in the reply says which happened |
| All or nothing | A failure puts everything back. If the command is killed, the next `kscript lib get`, `add`, `why` or `update` repairs the folders. Ctrl+C is such a kill |

#### Your user-wide tools

`kscript lib update [PACKAGE...] --global [--dry-run]` moves the tools that `kscript lib list --global` shows to the versions of your KScript release, without the network. It reads and writes nothing of the project you stand in, and a version that the project pins does not choose the release. The reply has the same shape, with `scope` `Global`.

| Tool | What happens |
| --- | --- |
| A `kscript/` command with a newer release | Its stored copy is replaced. All of them, or none. A command that is killed while it replaces them can leave some new and some old, each whole. Run it again |
| The new version needs a project's rights | Stays, `reason` `right`. Nothing gives a user-wide tool a right |
| The new version has no command of that name | Stays, `reason` `command` |
| Added from a folder | Stays, `reason` `local`. Add it again from the folder |
| Declared by its version, such as `kscript/fmt` | Comes with `kscript` itself, so it is current |

Naming a tool that cannot move is refused with `KS_PACKAGE_CONFLICT`. After `kscript/ide` or `kscript/chrome` moved, run `kscript ide install` or `kscript chrome extension` again.

A project of the last KScript release, for example from `kscript make app shop --fullstack`:

```
$ kscript update          # the new release, with its libraries
$ cd shop
$ kscript lib update      # moves the copies up, renews the locks
$ kscript test
```

| The locks stay as they were when | `locks.why` | Then |
| --- | --- | --- |
| The main program or a moved library does not compile, as after `--anyway`, or the tests cannot be loaded | `compile` | Change your code, then run the commands in `locks.run` |
| A lock cannot be written | `write` | Make it writable, then run the commands in `locks.run` |

Tests: [library_updates.rs](../tests/library_updates.rs). Every pull request also moves the starters of the last release to the new build ([starter_upgrade.py](../tools/starter_upgrade.py)).

### Select labels

Start with `kscript make app demo` and enter the new directory. The [starter manifest](../examples/starter/kscript.json) includes two tools. Add local libraries under the same `dependencies` key. For example, an application with a pricing library and an optional batch processor could use the following manifest.

```json
{
  "schemaVersion": 1,
  "dependencies": {
    "acme/pricing": { "path": "libs/pricing" },
    "acme/jobs": { "path": "libs/jobs", "labels": ["batch", "internal"] },
    "kscript/mcp": { "version": "0.1.0", "labels": ["dev", "local"] },
    "kscript/fmt": { "version": "0.1.0", "labels": ["dev", "ci"] }
  }
}
```

Labels are **exclusion tags**. A match on **any** tag excludes that dependency. Custom labels can describe deployment roles without changing the compiler. Use lowercase letters, digits and interior hyphens. An unlabelled library is always eligible. `devDependencies` is shorthand for development dependencies with `dev` and `local` labels.

| Destination | Select local inputs | Result for this example |
| --- | --- | --- |
| Developer | `kscript lib get` | Select every declared dependency |
| CI | `kscript lib get --omit=local` | Keep the formatter and both libraries, omit MCP |
| Web production | `kscript lib get --omit=dev,local,ci --omit=batch` | Keep pricing only |
| Worker production | `kscript lib get --omit=dev,local,ci` | Keep pricing and jobs |

`lib get` operates offline. It checks selected local inputs and records the omission set in `kscript.libs.lock` beside the manifest. Each successful call replaces the previous selection. Run it without omissions to restore eligibility. It neither downloads binaries nor deletes source folders. Use separate build directories for different deployment profiles. Re-run selection after editing the manifest. Importing an excluded package fails, including when the code is still present on disk. Separate entry points make required imports explicit.

Three decisions stay independent.

1. **Selection** filters dependencies and tools. Review the selected and omitted names in the command result.
2. **Execution environment** defaults to `prod`. Use `--env dev`, `--env local`, `--env ci` or `KSCRIPT_ENV`. An explicit production setting blocks promotion. `build` and `emit-rust` require an explicit non-production flag to include developer code, even from a development shell. The labels `dev`, `local` and `ci` also mark source packages as development-only. Custom labels alone do not grant permissions.
3. **Integrity** comes from locks. `kscript lock` writes `kscript.lock`. `kscript lock --env dev` writes `kscript.dev.lock` for non-production use. A run without `--locked` writes them too. [One lock](#one-lock-for-a-project) covers every program of the project. The files cannot substitute for each other. `--locked` and `kscript deploy` fail on any difference in a loaded package or in `kscript.json`, so CI and production run only what was committed. Use `--locked` in CI and release builds.

```mermaid
flowchart TD
    A["kscript.json and requested omissions"] --> B{"Any label matches?"}
    B -- Yes --> C["Exclude from resolution"]
    B -- No --> D{"Allowed in this environment?"}
    D -- No --> C
    D -- Yes --> E{"Source or tool?"}
    E -- Source --> F["Verify graph lock and compile reachable imports"]
    E -- Tool --> G["Require installed tool support"]
    F --> H["Application executable"]
    G --> I["Developer or CI command"]
```

### The folder of a project

A program or test belongs to the nearest folder at or above its file that holds a `kscript.json`, up to eight folders up. So `scripts/import.kscript` and `tests/price.test.kscript` are files of the project above them.

| Rule | Detail |
| --- | --- |
| Packages | Every program and test uses the `dependencies` of that `kscript.json` |
| Relative imports | Any file of the project: `import "../lib/text.kscript" as text` from `scripts/` or `tests/` |
| `KS_IMPORT_PATH` | A path out of the project, through a link, into the folder of a dependency, or into a folder with its own `kscript.json` |
| A folder with its own `kscript.json` | Another project. It takes nothing from the one above |
| No `kscript.json` | The folder of the file, as before |
| A test inside a library | Imports the files of that library. It finds shared packages in the project around it, and only those that the library declares |

Tests: [project_root.rs](../tests/project_root.rs).

`"kscript"` names the release or series that runs the project, such as `"0.18.0"` or `"0.18"`. [`kscript version pin`](install.md#switching-versions) writes it. Anything else is `KS_MANIFEST`. A lock does not cover it. A [library](#decision-release-the-catalogue-apart-from-the-compiler) states a range of compilers under the same key instead.

### One lock for a project

Decided 29 December 2026 by the owner, in place of the lock with a list of rights for each program ([what is no longer guaranteed](security.md#what-the-lock-and-the-file-host-no-longer-guarantee)). The lock lies beside `kscript.json`. It holds the digest of `kscript.json` and, for each package file that was loaded, the package's name and version and the digests of the file and of the package's manifest. `kscript.lock` is that of production, `kscript.dev.lock` that of development and the tests. It holds no right: grants live in `kscript.json` and are checked for each package when a program is compiled.

| Command | Writes |
| --- | --- |
| A run, build, check or test without `--locked` | What it loaded, into the lock of its environment. A project that loads no package gets no lock this way |
| `kscript lock` | What the main program loads. A `kscript.dev.lock` that is there is renewed too, with the tests, and `development` in the reply says so |
| `kscript lock scripts/import.kscript` | What that program loads |
| `kscript lock --tests` | What the tests and `@example` blocks load, in `kscript.dev.lock` only |

Add `--env dev` for the development lock of a program. A write keeps what only another program loads, as long as the file is there. To drop all of that, delete the lock and write it again.

| With `--locked` | Then |
| --- | --- |
| Each loaded file and `kscript.json` are as the lock holds them | Runs |
| A file, version or manifest of a loaded package differs, or a package is at another path | `KS_LOCK_DRIFT` with `fix: package-changed` |
| A loaded package is not in the lock | `KS_LOCK_DRIFT` with `fix: package-unlisted` |
| `kscript.json` differs, a wider or narrower grant or `http` entry included | `KS_LOCK_DRIFT` with `fix: manifest-changed` |
| The lock is a stub, reformatted, from another environment or of an older form | `KS_LOCK_DRIFT` |
| The project has no lock | `KS_LOCK_MISSING` |

`--locked` does not look at the application's own files, so it passes a new or removed import between a file of yours and a package that the lock already holds. Entries that the program does not load are not looked at either.

| Rule | Detail |
| --- | --- |
| Without `--locked` | A difference is written. When the record of a package that the lock held is replaced, one line on stderr names the package. A package that somebody else changed, by hand or with `git pull`, is taken. An installed package keeps its `pin`, which is checked on every load |
| Automation | Pass `--locked` on every command, from the first one on a fresh checkout: a command without it can rewrite the lock that the next one compares with |
| Several processes | They write the lock one at a time and each keeps what the others wrote. No file for this stays in the project |
| A lock that cannot be written | The program runs |
| The tests of a library | Write and read the `kscript.dev.lock` of the project around it, without the digest of its `kscript.json` |
| A project further down | Has its own lock. `kscript lock --tests` leaves its tests out, installed or not |

The lock names no programs. The editor reads a program in a folder of the project when it is open, imported or a test, and no longer because a lock listed it, so a rename does not reach the others.

`KSCRIPT_ENV`, `kscript` in `kscript.json`, `settings`, the `port` of `http` and of an environment, and the application's `check`, `fmt` and `agents` are outside the digest of `kscript.json`, so a change of them needs no new lock. A change of `log`, or of the `origin` or `headers` of an environment, changes it, and `--locked` refuses it. Tests: [project_locks.rs](../tests/project_locks.rs).

### Rights of the first-party libraries

Decided 29 December 2026 by the owner. A `kscript/` library that the application names by its own path has the rights that the publisher's signed list gives it, without a line beside `"path"`. The first signed list is that of `catalog/1356.1`, and `kscript` takes no older one. That minimum is raised, to the release that does it, whenever a right is taken from a package in the list; an older signed list could still give it otherwise. The list is in no KScript release yet. A release carries it, with the index and its signature, in the developer profile; `kscript update` and uninstall treat it as part of the program. The production `kscript` is built without host support, so it applies no right and reads no list, and its archive carries none. An application that was built has its rights from the build.

| Rule | Detail |
| --- | --- |
| Signed | `kscript-rights-v1.json` is read only when the signed release index names it with its digest and its tag. A build without the publisher's key reads none |
| The same bytes | The version and the digests of `kscript.json`, the entry and every part are those of the list. A changed, copied under another name or older package gets nothing |
| A ceiling | `kscript` holds for each name the most that any list can give it. A right above it is dropped |
| Only your own line | A package that a library brings gets nothing by this |
| `false` | `"write": false` beside `"path"` takes the right away, whatever the list says |
| The lock | The record of the package holds `listed`, the SHA-256 of the rights the list added. `--locked` answers `KS_LOCK_DRIFT` with `fix: rights-changed` when they differ, and a plain run says what the list now gives |
| Flags | Nothing on the command line is replaced: `--service`, `--read`, `--write` and `--edit` stay needed |
| Explain | `kscript tree FILE --why NAME` shows them as `listedRights`, and `newest` when the publisher has a newer version. So does `kscript lib list` |
| Rights by version | Where the release has `kscript-rights-v2.json`, it counts in place of the list of one version: an older version keeps the rights of its own bytes, and a withdrawn one does not load ([what that no longer guarantees](security.md#rights-that-no-line-of-kscriptjson-gives)) |

### Install and select tools

Use the [prebuilt installer](install.md) to install `kscript`. The developer profile includes the formatter, the two protocol packages and host support. The production CLI excludes these features.

An absolute `KSCRIPT_HOME` overrides the user configuration directory. The CLI uses the current directory's manifest for tool declarations. If there is no local manifest, the installed CLI checks its installation root, normally `~/.kscript/kscript.json`. To enable user-wide tools, put the [starter declarations](../examples/starter/kscript.json) there and run `kscript lib get --global`. A local project takes precedence even when its pin is invalid or omitted. Application imports never search user-wide tools. Keep the installation directory trusted.

| Command | Where it runs |
| --- | --- |
| `kscript mcp --env local` | The development CLI needs the optional MCP library and its exact project or user declaration. The [assistant server](mcp.md) is available in local and dev. |
| `kscript fmt --check` | The CLI invokes its installed sibling `kscript-fmt`. Formatting is available in dev, local and CI. The compiler never searches a package for an executable. |
| `kscript css styles --out public` | The CLI invokes its installed sibling `kscript-css` to compile [stylesheets](language.md#stylesheets-kscript-css). Dev, local and CI. |
| `kscript context` | Show the selected environment, registered commands and installed build features. A registered command may be unavailable. |

The formatter executable may also be invoked directly by CI. Omissions govern KScript's resolver and dispatcher. A person who can execute arbitrary installed programs can run a helper directly. Exclude those binaries from production images. A future signed tool installer should support side-by-side project and user versions, explicit updates, uninstall, digest verification and revocation. Never run install hooks or load arbitrary project-native plugins inside the compiler.

## What changes

The existing system has several useful concepts. [Runtime packages](https://github.com/orimovo/kscript/blob/master/KScript.IO/IOPackage.cs) register commands and implementations in C#. [Source libraries](https://github.com/orimovo/kscript/blob/master/docs/projects.md) use library discovery and `lib add`. [Providers](https://github.com/orimovo/kscript/blob/master/docs/environments.md) have a separate installation lifecycle. [Extensions](https://github.com/orimovo/kscript/blob/master/docs/extending.md) can add methods to types.

The proposal gives authors one manifest, one resolver, scoped graph locks and one public entry point per package. Preserve different execution privileges. Keep the core small enough that installing a string helper does not pull in a web server or deployment tools.

| Kind | What it exposes | Where it runs |
| --- | --- | --- |
| Standard module | Explicit `std/io` or `std/http` import | Optional library over bounded host operations. HTTP routing stays outside the core. |
| Library | Functions, types, scoped methods, middleware, components | Checked KScript with declared effects |
| Provider | Typed deployment or development operations | Separately authorised isolated process, excluded from app builds |
| Foreign extension | Versioned interface and explicit data exchange | Isolated worker or restricted WebAssembly prototype. No third-party in-process native loading by default |

## A small package

```text
acme/reports/
  kscript.json
  src/index.kscript
  src/internal/render.kscript
  tests/render.kscript
  examples/basic.kscript
  README.md
  LICENSE
```

Proposed manifest for a library that produces a report string. The application writes the file.

```json
{
  "schemaVersion": 1,
  "name": "acme/reports",
  "kind": "library",
  "version": "1.0.0",
  "exports": { ".": "src/index.kscript" },
  "dependencies": {},
  "capabilities": []
}
```

Only declared exports are importable. Forbid deep imports and implicit global registration. Derive signatures, documentation, permission requirements and editor hints from exported declarations. Split registration metadata from host implementation. Validate descriptors without running author code. Make extension methods opt-in at the import site. Diagnose collisions with both origins and require qualification. Disallow dependency overrides of core validation, secret handling or operators.

## Author and consumer workflow

Proposed commands share a resolver and policy engine.

| Command | Contract |
| --- | --- |
| `kscript make lib acme/reports reports` | Scaffold the layout, smoke test and minimal manifest |
| `kscript add acme/reports@1` | Resolve against the configured registry, preview dependency and permission changes and update the manifest and lock deliberately |
| `kscript restore --locked --offline` | Use verified cached artifacts, fail on missing input or drift, never run hooks |
| `kscript tree --why acme/reports` | Explain dependency edges, selected version, origin, digest and effective grants |
| `kscript audit` | Report advisories and affected symbols, unknown coverage and remediation |
| `kscript lib update acme/reports` | Show API, provenance and permission differences of a package from a registry before acceptance. [Built for `kscript/` libraries](#move-libraries-up), without the API differences |
| `kscript pack --dry-run` | Show allowlisted files, licence, export diff, size and deterministic digest |
| `kscript publish` | Require separate publisher authority, verified provenance and immutable versions |

### Resolution rules

Bind each namespace to an explicit registry and publisher identity. Never fall back from private names to public sources. Reserve `std`. Reject ambiguous names, cycles, incompatible constraints and unsupported toolchains with a dependency chain. Start with one resolved version per identity. Pin Git sources to full revisions and content digests. Restrict local overrides to explicit development configuration.

The application commits `kscript.lock` with every transitive identity, exact version, source, digest, dependency edge, variant, declared effects and verification metadata. Keep grants in application policy, separate from dependency requests. Verify cached bytes on use. A new digest under an existing release, changed signing identity or permission expansion blocks unattended updates.

## Migration exercise

Port `integer-math` as a pure library, `app-cache` with a narrow cache interface, `request-id` as explicit middleware and a deployment provider in isolation. Map old imports and existing pinned versions to qualified identities. Emit a reviewable manifest and lock diff. Keep legacy install commands as transitional frontends where equivalent. Refuse ambiguous or unverified mappings. Compare behaviour, public API, documentation, cold restore time and shipped binary contents before retiring any old path.

## Library commands and imported methods

Developer installs include a separate offline catalogue. Run `kscript lib add kscript/test` or `kscript lib add kscript/http@^0.2.0` in your project. ⚠️ A `kscript/` library becomes a line without `path`, taken from the [store](#libraries-without-a-path) with no network, unless the project keeps one in a folder; then it is a folder too. A library that the store lacks is `KS_LIBRARY_MISSING`, and nothing changes: `kscript update` fills the store. Other dependencies are local paths. The command preserves existing user files and reports the manifest and source digests. An add that fails removes only the files it made. When the package shares one the project lacks, `missing` names it: add that one first. A copy that `kscript.json` lists already stays, so a project that lost its `libraries` folder gets each one back with its own `lib add`. Run `kscript lock main.kscript` after reviewing new imports and require `--locked` for deployment. The included version must match your selector.

A self-contained library can register a command by adding `"commands": {"greet": "run"}` to its library manifest. Its exported entry point can be as simple as

```kscript
export fn run(args: list): map => {message: args->join(" ")}
```

Run `kscript lib add ./my-library` in a project, then `kscript greet user create "Sam Lee"`. The export receives `["user", "create", "Sam Lee"]` and decides how to handle the subcommands. A final `--json` and the CLI environment selector remain CLI options. The project snapshot lives in `.kscript-tools` at the project root. Run commands from that directory.

Use `kscript lib add ./my-library --global` for a command available across projects. The installation stores the snapshot in its tools directory. `kscript help` and the `libraryCommands` field of `kscript context --json` show command names, full library names and scope. Use `kscript lib list` for project registrations and `kscript lib list --global` for user registrations.

When `acme/welcome` and `example/hello` both provide `greet`, use `kscript acme/welcome user create "Sam Lee"` or `kscript example/hello user create "Sam Lee"`. A project registration takes precedence over a global copy of the same package. A short name with multiple owners reports a conflict.

Each simple command uses one self-contained export. Imports, executable hooks and implicit grants are unavailable. Command results are data. The developer formatter belongs to `kscript/fmt`, so `kscript kscript/fmt main.kscript --env dev` always selects the installed formatter. The global IDE and [Chrome](install.md#chrome-syntax-highlighting) integrations verify their registrations against the installed catalogue before a native action. Explicit production mode disables developer commands.

### A command that works in the project

`kscript db` of `kscript/database` is one. The library writes it, and it sees the models and files of the project as the main program does.

```json
{ "folders": ["database/migrations"], "commands": { "db": { "program": "command" } } }
```

```text
import "kscript/orm" as orm
fn files(): list<map> => projectBlocks("migrations")
fn models(): list<map> => projectBlocks("kscript/orm")
export fn command(words: list<string>): map {
    return {text: "{files().length} files, {models().length} models", exitCode: 0}
}
```

| Part | Rule |
| --- | --- |
| `projectBlocks("migrations")` | The files of a folder that the library declares, by name. Each exports exactly one block, or `KS_FOLDER` |
| `projectBlocks("kscript/orm")` | Every block at the top of a module of the project that this library makes |
| `projectBlocks("kscript/queue")` in `kscript/queue` itself | The same for the library's own blocks, also those of the main program. Only its own command sees them. In every other program the list is empty |
| Its result | A list of `{file, name, block}`. The compiler fills it in, so a built program has it too. It reads nothing when it runs |
| Where it may stand | As the whole body of a library function without parameters |
| `command(words)` | Gets every word after the name. Returns `text`, and if it likes `exitCode` and `files` |
| `files` | New files as `{path: "migrations/0002_x.kscript", text: ".."}`, in a folder of the library. All of them or none, and never over one that is there |
| What the command prints | `echo`, also in a block of the project that it runs. Without a terminal it goes to standard error, so that standard output is one JSON document |
| The project's own program | Is checked and locked as usual, and does not run |
| Rights | None without a flag: `--service`, `--connect`, `--read`, `--read-env`, `--exec`. Also `--deadline` and `--memory`. Every word after `--` goes to the library |
| Time | One call may take as long as the run, 15 minutes or `--deadline` |
| Labels | None. `kscript lib add` keeps it an ordinary library, because programs import it too |
| Production | Refused in [production](settings.md#choose-an-environment), also when `.env` names it. The production CLI has no such commands |
| Environment | The one that `kscript run` [chooses](settings.md#choose-an-environment). In `KSCRIPT_ENV` only `local`, `dev` and `ci` are taken here. `--env` is a word for the library |

`kscript help` lists them. A library in the project's own folder needs no pin for this. Tests: [project_blocks.rs](../tests/project_blocks.rs).

A direct import can offer a method using a required, typed first parameter named `self`. With `export fn doubled(self: int): int => self * 2` in `math.kscript`, the following compiles to a normal call.

```kscript fragment
import "./math.kscript" as math
echo 21->doubled()
```

A name collision requires a qualified call such as `math.doubled(21)`. There is no global method registry. The CLI resolves imported completion candidates against the project graph. The isolated language server handles a single buffer at a time.

## Environment and deployment commands

### Named run environments

Use a development CLI with host support and a matching catalogue. Copy [main.kscript](../examples/run/main.kscript), [checks.kscript](../examples/run/checks.kscript) and [environments.kscript](../examples/run/environments.kscript) to a fresh directory. Start there with `KSCRIPT_ENV` unset. The two scripts print their names. This is [environments.kscript](../examples/run/environments.kscript).

```kscript
import "kscript/run" as environment

environment local(default) {
    run(as: script, entry: "main.kscript")
}

environment mail(extends: local) {
    provide(mailpit)
}

environment test(extends: mail) {
    without(mailpit)
    run(entry: "checks.kscript")
}
```

```sh
kscript lib add kscript/run
kscript run --list
kscript run --env mail --plan
kscript run --env test --plan
kscript deploy --lock
kscript
kscript run --env test
```

The first plan lists `mailpit`. The child inherits the setup, removes the provider and selects `checks.kscript`. Neither plan starts a service. Review the declarations and dependencies before creating the shared command lock. The last two commands print `Local application` and `Test application` respectively. A changed declaration requires a new review and `kscript deploy --lock`. Use the separate application lock to pin script imports.

An explicit `--env` selects the target ahead of `KSCRIPT_ENV`. Otherwise the CLI checks `KSCRIPT_ENV` in the project’s `.env`, then matching `.env.NAME` files. `kscript env` says [which one runs and why](settings.md#choose-an-environment). Use `--env none` to bypass setup. An ambient `KSCRIPT_ENV=prod` disables developer selection. The host checks required variables. A script gets a value only when [its own settings](#a-script-gets-the-values-it-asks-for) name it. An explicit script, also one in a folder of the project, gets the environment too. It runs once and skips automatic steps, services and reloads. `run(args:)` of the block are the [script arguments](language.md#script-arguments) of the entry where you name no file, such as `run(args: ["--times", "2"])`. Words that you type after a file's name stand in their place. The words of a file grant nothing: a right such as `--read` is typed on the command line.

A `restart:` that you write starts a service or a script of a local run again after it ends: `"on-failure"` after an error, `"always"` or `"unless-stopped"` also without one. The wait is 1 second and doubles up to 30, and is 1 again after a run of a minute. Nothing is started again without it, also where `run(as: service)` says `"on-failure"` by itself. For a service, `"on-failure"` needs `kscript/run` 0.11.4 or later, which tells a written policy from that default. Ctrl+C, a limit such as `--steps` or `--memory`, a right that is missing and words that the script does not take end it for good. Each start has a `temp:` folder of its own. A site is not started again, because a save reloads it. A file that you name runs once. `kscript FILE` prints what the script prints, and `kscript run FILE` a JSON result. The names `prod`, `dev`, `local` and `ci` only choose the packages when no block has that name. Use an explicit deployment grant for container destinations. `steps(deploy: [..])` of `kscript/run` names programs that `kscript deploy` runs before the plan, such as a check of your own. Each is granted with `--step-exec` and its full path, beside `--exec`, and no other program may be granted so. They run one after the other in the project's folder, without variables of yours, for at most 300 seconds each. One that fails stops the deployment before anything of the plan starts. `--plan` lists them under `deploying`. `--lock` refuses a program that is not named without a folder, and more than 16. It asks the targets in name order, with 5 seconds for all of them. A target that it cannot ask is named with a code on stderr, and `--plan` still refuses its programs. After one has used up the time, later ones can be named with `KS_TIMEOUT`. There is no hook for while a site runs. With multiple targets, mark one `default` or select a name. A run takes `production` only by its name, also when it is marked. Deployment takes the marked one. Unknown parents and inheritance cycles fail discovery or planning. Explicit script paths take precedence over the configured entry. To run a site, use `setup->run(as: site, port: 8080)` with a web entry point. See [kscript/run](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-run) for settings and required variables.

### A script gets the values it asks for

A script has no automatic access to the values of an environment. It gets one value when three things agree.

| | Who | How |
| --- | --- | --- |
| 1 | The source asks for it by name | A field of a [`settings` block](settings.md) in a file of the application |
| 2 | The project gives it | `env(set:)`, `config({..})`, `kscript.json`, `.env.NAME` or `.env` |
| 3 | You allow what is outside the project | `--read-env NAME` for a variable of your shell |

- A package gets a variable only when the application delegates it by name with `"host": ["env:NAME"]`. It then reads the same sources.
- Nothing lists the names or values that no one declared.

### Environments in the lock

| File | Holds | Never holds |
| --- | --- | --- |
| `kscript.command-deploy.lock` | The digest of `environments.kscript`, so a change of `env(set:)` or `config({..})` needs a new lock | Anything of a `.env` file |

`kscript.lock` holds `kscript.json` by its digest, without `settings`, the ports and the [`check`](formatting.md#levels-for-a-project) of the application, so you change those without a new lock. A change of `log`, or of the [`origin`](security.md#loosening-http-defaults) or headers of an environment, gives `KS_LOCK_DRIFT` with `--locked`. It holds no setting.

### Steps, reloads and local services

Create a site with `kscript make app demo --api --database none`. In its directory run `kscript lib add kscript/run` and copy [the managed example](../examples/run/managed/environments.kscript) to `environments.kscript`. Supply a trusted executable named `record` that takes one message argument. Review the example and both plans before locking.

```sh
kscript run --plan
kscript run --env mail --plan
kscript deploy --lock
kscript lock main.kscript
kscript run --step-exec /opt/tools/record --locked
```

The local site runs `record` once before launch and once on shutdown. Edit the response to `/api/health` and request it again. `reload: true` is the [reload of `kscript serve`](http.md#save-and-the-page-follows), also without a terminal and with `--locked`. Restart for changed packages, rights and setups. Stop with Ctrl+C or SIGTERM.

Use a separate `--step-exec` for each executable basename. Steps run in the project directory with a cleared environment. String commands split on whitespace. Use argument lists for spaces. Steps receive declared setup variables and required names only with a matching `--pass-env KEY` for each. Values come from the setup, process, selected file and base `.env`, in that order.

#### Migrate as the server starts

A server with a fixed command, such as a container, takes the flag or the variable:

```sh
kscript serve --migrate --service /srv/app/bin/kscript-services
KSCRIPT_SERVE_MIGRATE=1 kscript serve --service /srv/app/bin/kscript-services
```

It needs `kscript/database` in the project and runs [`db migrate`](security.md#the-operator-runs-a-migration) before it listens. A migration that fails, or one that would delete data, stops the start. It does not set `KSCRIPT_ENV` for the migration. With `--service local` `serve` migrates already, and the flag changes nothing. A built program has no migration command.

#### Databases and other services

```sh
kscript run --env local --plan
kscript run --env local --docker "$(realpath "$(command -v docker)")" --pass-env DATABASE_PASSWORD
```

`provide(postgres)` in an environment starts PostgreSQL before the application. The same word starts it [beside the application on a server](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-server#a-database-beside-the-application). `kscript make app shop --api --database postgres` writes all of it.

| Step | What happens |
| --- | --- |
| Plan | Shows each service, each `docker pull` that may run, and the names of the secrets |
| Image | Each provider has one that is [pinned by its digest](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-run#local-services-and-steps). It is fetched only when it is missing |
| Secret | You write `DATABASE_PASSWORD=` in `.env` and allow it with `--pass-env`. The container gets a file, `/run/secrets/DATABASE_PASSWORD`. No command, variable or `docker inspect` shows it |
| Start | Without root, with a read-only disk, no capabilities, and ports on this machine only |
| Ready | The application starts when the service answers, after waiting migrations. The limit is 90 seconds |
| End | The container goes and its data stays in a volume |

A service of your own can be set up by files of the project. `service(name: "web", image: nginx, files: {"/etc/nginx/nginx.conf": "nginx.conf"})` gives the container a read-only copy of `nginx.conf`, and `entrypoint:` starts another program than the image does. A file has a name inside the project with letters, digits, `-`, `_` and `.`. It is text of at most 64 KiB, all of them together at most 256 KiB, and at most 16 for one service. A link, a file with a second name and a hidden name, such as `.env` or `.secrets`, are refused before anything starts. A file with a secret whose name is not hidden, such as `service-account.json` or `terraform.tfstate`, is given like any other, so read `copies` and `images` in the plan before you add `--docker`. `kscript run --plan` shows for each service which file goes where, as `copies`, and the words of its `entrypoint:`, as `entrypoints`. Both work with `kscript run` on this machine, and need a library catalogue that has them.

`external: true` is for a service that runs already. This needs the next library catalogue: an older one configures existing services and starts only those with `image:`.

The host starts services in name order and waits for configured probes before running startup steps. A step has 30 seconds, a service 90 seconds to answer, and a missing image 15 minutes to arrive. A failed startup skips the application and shutdown steps. Once started, the application runs shutdown steps even after an error. The host stops identified containers in reverse order, including on partial startup failure. Forced termination or a lost Docker response can leave a container running. Review all grants and arguments as trusted code. The preview shows step counts and service names and never starts a process.

### Direct Docker registrations

Use a development CLI and matching catalogue with command discovery. Save [this example](../examples/deploy/environments.kscript) as `environments.kscript` in the project root. The example image digest is a placeholder.

```kscript
import "kscript/docker" as environment

fn worker(): string => "registry.example.org/team/worker@sha256:" + "a"->repeat(64)

environment { name: "staging", image: worker(), port: 8081, restart: "unless-stopped" }
environment { name: "production", image: worker(), port: 8080, restart: "unless-stopped" }
```

```sh
kscript lib add kscript/docker
kscript deploy --list
kscript deploy --env staging --plan
kscript deploy --lock
kscript deploy --env production --plan
```

The [provider source tree](https://github.com/orimovo/kscript-libraries/tree/main/providers) contains command providers such as Fly and Docker. Import names and application installation paths stay the same. The [Docker manifest](https://github.com/orimovo/kscript-libraries/blob/main/providers/kscript-docker/kscript.json) declares the command, input file, selector option and handler. The CLI also looks in `environments/*.kscript` directly under the project root. A bare top-level block from a directly imported command provider registers one unique literal `name`. You choose the alias. Keep assignments, assertions and calls to `deploy` out of the top level. Use functions for shared values or [inherit a setup](https://github.com/orimovo/kscript-libraries/tree/main/examples/deploy). A [selector function](../examples/deploy/selector.kscript) chooses among targets in code instead. A project cannot mix it with registered blocks.

`--list` reads the names, files and providers without running a plan. A sole registered target can be selected implicitly. With several targets specify `--env NAME`. This chooses a target even when the name is `production`. The calling profile remains unchanged. An explicit `KSCRIPT_ENV=prod` or omission of the development packages disables deployment.

Planning invokes the selected provider in a graph without host effects. At a terminal `--plan` numbers each step and lays its input out over several lines; through a pipe or with `--json` it stays the JSON of the plan. Inspect the program, argument list, input and required variable names. Review every command input before writing `kscript.command-deploy.lock`. The lock covers the registered source files and imported dependencies. After changes review the diff and refresh it with `kscript deploy --lock`. The ordinary application lock is separate.

Execution requires a matching lock, an exact trusted executable via `--exec` and a `--pass-env NAME` grant for each required variable. Replace placeholder digests and verify target configuration first. See [command and process grants](processes.md#command-and-process-grants) and [the 17 provider guides](https://github.com/orimovo/kscript-libraries#deploy-an-environment). The examples cover offline planning and mock dispatch. They do not certify a live deployment, registry publishing, custom hooks or cross-provider recovery.

A plan can name a value without holding it. The marker `${env:NAME}` in an argument or in the JSON input, and `${file:NAME}` for a value that a program reads from a file (a key, a known-hosts line), are replaced only when `--exec` starts the process. Each name needs its own `--pass-env`, so a plan that uses a name you did not grant fails with `KS_GRANT`. A missing or empty value fails with `KS_ENV_MISSING` before anything starts. Values appear in no plan, log or error, and not in the child environment. An `env` value is escaped inside JSON, may not contain a line break and may not turn an argument into an option. A `file` value is written to a private file (mode 0600, in a private directory) that is removed when the command ends. Use `${host:NAME}` for a value that a program parses as a host: it must be a DNS name or IPv4 address (letters, digits, `.` and `-`, at most 253), so it cannot carry a `:`, a path or an option. Use `${folder:NAME}` for a local folder: it must start with `/` (so no Windows drive paths, which `rsync` reads as a host), not be `/` itself, with no `.`, `..`, empty or control-character parts. Any other shape fails with `KS_GRANT` before anything starts. A plan may also list `files`, absolute paths that must each be a regular, non-empty file before the program starts, such as `${folder:ROOT}/site/index.html`. A link, folder, empty or missing file fails with `KS_IO` and nothing runs. Use it to stop a command that deletes from running on an incomplete build. At most 16 names, 16 KiB each. The plan lists every name it uses in `values`, and `--plan` shows them in `passEnv`, so the lock review shows the whole grant. A name is a plan value or a child variable (`required`), never both. Granting a name lets the locked plan send that value anywhere the granted executable can reach, so use a variable made for the deploy (`DEPLOY_SSH_KEY`), not a general credential, and put a secret in a `file` or in the JSON input, since arguments are visible to other local users. A `file` value gets a final line break if it has none. A literal `${env:`, `${file:`, `${host:` or `${folder:` in a plan cannot be written, so a shell default for a variable named `host` or `folder` is refused. A folder left by a killed run is removed by the next run after twenty minutes. Scripts and plans never read the environment: only the library that builds the plan writes the marker.

### Plans with several steps

A provider that builds, pushes or uploads first gives `{steps: [...]}` instead of one command.

```json
{"steps": [
  {"program": "docker", "args": ["push", "--quiet", "registry.example.org/shop:${part:DEPLOY_RELEASE}"],
   "input": "", "required": [], "values": ["DEPLOY_RELEASE"], "timeout": 600}
]}
```

| Rule | Detail |
| --- | --- |
| Steps | 1 to 16, run in order. The first that fails ends the plan with `KS_COMMAND_EXIT`, naming its number and program |
| Grants | One `--exec` for each program, matched by file name. Every one must be used, and every name in `values` needs `--pass-env`. All of it is checked before the first step starts |
| `--plan` | Adds `exec`, the programs, and `passEnv`, the names, for the whole plan |
| `timeout` | 1 to 900 seconds for a step, 300 if left out |
| `files` | Checked just before the step, so an earlier one can make the file |
| Output | Withheld, as for one command. A failing build shows only its exit code: run it by hand to see why |

A step can use three more markers. `${part:NAME}` is a granted value that is one path or tag component: up to 128 letters, digits, `.`, `_` and `-`, starting with a letter or digit. `${temp:NAME}` is an empty private folder that all steps share, removed at the end. With `docker --config ${temp:DOCKER}`, a login stays out of your own Docker settings. `${digest:NAME}` is what an earlier step with `"digest": "NAME"` printed, and it must be exactly one `sha256:` digest. The last two are not variables and need no grant. An `input` that is only `${env:NAME}` is sent as it is, for a program that reads a password from standard input.

### Deploy from a run environment

A named run environment can also carry its deployment. See [blocks.kscript](../examples/deploy/blocks.kscript).

```kscript fragment
environment staging(extends: production) {
    run(port: 8081)
    deploy(to: docker(image: worker()))
}
```

`docker(...)` passes the setup built so far to the provider's `destination` hook. The provider must be a directly imported `deploy` command provider, otherwise discovery fails with `KS_IMPORT`. The target still belongs to `kscript/run`, whose plan handler checks the program and arguments. The plan matches a Docker registration with the same settings. A child must repeat `deploy`. Grants, locks and `--exec` work as above. See F13.

## Select a package version

`kscript lib add kscript/graph` takes the stable version from your installed catalogue. If there is none, it takes the one there is and says so. `kscript lib add kscript/graph@latest` fails instead, and names the version that exists. `kscript update` brings a newer catalogue. The offline catalogue contains one version of each included library. `stable` is an alias for `latest`. Use `alpha`, `beta`, `rc` or `preview` to opt into the corresponding prereleases. A missing version fails. Exact versions, caret and tilde ranges, wildcard components, comparisons and alternatives such as `'>=0.2.0 <0.3.0 || ^1.0.0'` are supported. A range only admits a prerelease when its matching branch names a prerelease of that same major, minor and patch. Metadata has no precedence. Exact package pins include metadata.

The CLI records the selected version, manifest digest and entry source digest in the application and `kscript.libs.lock`. A modified pinned file fails selection and loading. Existing local files and user declarations are preserved. Use `kscript lib add kscript/mcp`, `kscript/lsp`, `kscript/fmt` or `kscript/debug` for declarations that select tools supplied with the distribution. Adding a library never runs a build script. A [package-specific CI build](https://github.com/orimovo/kscript-libraries#custom-ci-builds) prepares extra artifacts on the publisher's builder.

The libraries repository creates immutable tags such as `http/v0.2.0` once the checks on main pass. A separate `kscript/vX.Y.Z` tag identifies the collection used by a compiler release. No moving tag is needed for channel selection.

## Exporting library contracts from separate files

A library can keep its types, enums, constants and interfaces in named files. Declare them in the package manifest. Only the entry contains executable definitions.

```json
{
  "schemaVersion": 1,
  "kind": "library",
  "name": "acme/orders",
  "version": "1.0.0",
  "exports": { ".": "src/index.kscript" },
  "parts": ["src/types.kscript", "src/status.kscript"],
  "dependencies": {}
}
```

For example, put `export enum Status { open, paid }` and `export const defaultStatus: Status = Status.open` in `src/status.kscript`. Clients can write `let state: orders.Status = orders.defaultStatus`. The compiler resolves a default argument in the defining module. The editor offers constants in value positions and navigates to the declaring file.

Each part has its own parser and shares the package namespace. Consumers import one package and use its public names, such as `orders.Status.paid`. Mark each public declaration with `export`. Keep internal declarations private. The manifest lists direct children of `src` in order. Duplicate paths, traversal, extra entry points and statements in a declaration file fail during checking. The catalogue, installed source pin and application lock cover every listed part. A package with one source file has the hash of that file.

A library can declare `"kscript/sql": {"shared": true}` under `dependencies`. The application chooses that dependency once, by path and pin, and determines its environment labels. `kscript lib add` installs the shared dependencies of a catalogue package. Declare a local package that shares others by its `path` in `kscript.json`, with the packages it shares, and run `kscript lib get`. A missing or omitted shared library causes resolution to fail. Libraries cannot choose a path outside their package using this feature.

See the [notebook](https://github.com/orimovo/kscript-libraries/tree/main/examples/notebook) for the typed web, SQL, ORM and authentication APIs. Read the [service grant](processes.md#optional-service-processes) before allowing libraries to call native services.

## Decision: release the catalogue apart from the compiler

**Agreed (17 December).** The user approved full implementation. It replaces the [AGENTS.md](../AGENTS.md) rule "Pin the upstream catalogue action for offline releases" with a tag-and-digest rule.

**Problem.** Every library change needed a second kscript-lang PR to move the catalogue pin, and every compiler feature needed a kscript-libraries PR to move the toolchain pin. During the F1 to F13 merges this caused stale locks, cancelled main runs and red library CI on main.

| Pin before | Where | Replaced by |
| --- | --- | --- |
| Catalogue action at one kscript-libraries commit | `.github/workflows/ci.yml`, `docs.yml` and `release.yml` | [catalogue.json](../catalogue.json): one `catalog/*` tag and the SHA-256 of its `kscript-libraries-v1.json` |
| kscript-lang commit for library CI | kscript-libraries `.github/workflows/libraries.yml` | kscript-lang main, resolved once per run |

### What changed

| Step | Change |
| --- | --- |
| A · Stand-in packages | Each test builds the packages it needs with `Catalogue::new().add(stand_in::lsp())` from [tests/support](../tests/support/builder.rs), in the release format with a `fixture` marker. The MCP, DAP, LSP and IDE handlers in [tests/support/stand_ins](../tests/support/stand_ins/lsp.kscript) are written from the protocol specifications, not copies of library sources. `catalogue`, `projects`, `update`, `lsp`, `mcp`, `debug` and `commands` pass with them, offline. A case that runs real library code calls `support::needs_released_catalogue!()` from [tests/support](../tests/support/mod.rs) and returns early without a release. A stand-in case runs against the release when `KSCRIPT_CATALOG` names one |
| B · Compatibility job | [compatibility.yml](../.github/workflows/compatibility.yml) runs nightly and on demand against the pinned tag, the newest `catalog/*` release and a catalogue built from libraries main. It runs the catalogue tests with `KSCRIPT_REQUIRE_RELEASED_CATALOGUE=1`, so a marked case fails instead of skipping, and the first application guide. A failure opens or updates one issue. A release calls it for the pinned tag |
| C · Catalogue by release tag | [tools/catalogue.py](../tools/catalogue.py) `fetch` downloads the pinned tag and checks the catalogue digest, the editor digest, `SHA256SUMS`, artifact tags and a signed index's tag. A mismatch fails CI, the docs site and the release. A release refuses a catalogue older than the previous release's |
| D · Library CI on kscript-lang main | A library manifest may declare `"kscript": ">=0.5.0"`. Loading the package or `kscript lib add` fails with `KS_PACKAGE_VERSION` and reports `required` and `compiler`. kscript-libraries `catalog.py --compiler VERSION` leaves out packages that version cannot load |
| Signing | A developer CLI built with `KSCRIPT_CATALOGUE_PUBLIC_KEY` requires the Ed25519-signed `kscript-registry-v1.json` index beside the catalogue. It fails with `KS_CATALOG_SIGNATURE` on a missing, invalid or foreign signature, a tampered tag or a digest mismatch. The installer runs that check through the staged CLI and refuses a lower signed tag or an unsigned replacement. A build from source has no key and still accepts an unsigned catalogue |

### Which catalogue a release takes

**Decided (29 December, the owner).** No pull request raises the pin on its own any more. [Cut release](../.github/workflows/cut-release.yml) pins the newest signed `catalog/*` release: it verifies the publisher's signature and the digests, writes the tag and SHA-256 into `catalogue.json` of the release commit, and locks `site/` again. The release run then runs the catalogue tests against that pin, and a failure stops the release. A release without a signature is passed over, one whose signature does not verify stops the cut, and the tag never goes down. A pull request that needs a newer catalogue raises the pin itself. The nightly compatibility run stays as an early warning.

### What is kept

| Guarantee | How |
| --- | --- |
| Offline install | Unchanged. The release archive and the installer still carry one catalogue |
| Reviewed content with a known digest | `catalogue.json` records the SHA-256. CI, the docs site and the release check it |
| Reproducible CI | PR CI uses in-test stand-ins and the exact pinned release |
| No library sources in this repository | The stand-ins are test-written protocol handlers only. The reviewed host adapters stay in the released catalogue |

### Evidence

| Check | Result |
| --- | --- |
| Test files that need a catalogue, measured with `cargo test --all-features` and no `KSCRIPT_CATALOG` | 13, not the six first estimated. Also `commands`, `cli`, `profiles`, `service_workers`, `block_editor` and the adapter tests in `io`, `process`, `connect` and `fast_build` |
| The six catalogue test files with the fixture | Pass offline. Library-behaviour cases skip and run in the release pass |
| Full `cargo test --all-features` | With the fixture: 558 passed. With `catalog/89.1` and `KSCRIPT_REQUIRE_RELEASED_CATALOGUE=1`: 558 passed, 0 failed. `catalog/45.1` failed two deploy cases because it predates the docker 0.3.0 example |
| Python range port against `Version::satisfies` | 25 shared cases agree (kscript-libraries `tests/compiler_range_cases.txt`) |
| Production CLI size | Unchanged at 1,713,744 bytes on macOS arm64. The catalogue and its signature check exist only in developer builds |

### Resolved questions

| Question | Decision |
| --- | --- |
| Catalogue signing | Required since 24 December. A release stops before it builds when no publisher key is set or the pinned catalogue is unsigned, and every released developer CLI checks the signature. The library repository publishes nothing unsigned. See [security](security.md) |
| A feature that spans both repositories | Land the compiler first. The library's `"kscript"` range keeps it out of a catalogue release until a compiler that meets the range ships |
| How the CLI reads `"kscript"` ranges | `KS_PACKAGE_VERSION` with `required` and `compiler` fields |
| Who owns a compatibility failure | The author of the change that broke it. Otherwise the release owner |

**Acceptance.** A kscript-libraries PR that changes only library code merges with no kscript-lang PR. A compiler PR merges with no kscript-libraries PR. A release names one `catalog/*` tag and checks its digest. The six catalogue test files pass with the fixture catalogue, offline.

**Security review.** An independent review covered a tampered tag, a digest mismatch, an out-of-range package, a downgraded catalogue, a missing or invalid signature and a stale fixture. Findings without a regression test stay in the [scratch pad](../SCRATCHPAD.md).

## Decision: one import for several libraries

**Agreed (24 December).** The user decided that a normal page needs one import, `import "kscript/website" as web`, that `lib add` installs what it needs and that a bundle grants nothing.

A bundle is an ordinary library whose entry file offers other libraries as members. `kscript/website` is the first, with the release after 0.16.0.

```text
/// Escapes text for HTML.
export import "kscript/html" as html
/// The `routes { ... }` block and the replies of a handler.
export import "kscript/routes" as routes
```

```json
{
  "dependencies": {
    "kscript/html": { "shared": true },
    "kscript/routes": { "shared": true }
  }
}
```

### Rules

| Rule | Behaviour |
| --- | --- |
| Where `export import` stands | In the entry file of a library, for a package it declares as `{"shared": true}`. Anywhere else, a path, a list, no `as`, a name used twice or the name `bootstrap` is `KS_REEXPORT` |
| `web.html` | Exactly the module `import "kscript/html" as html` gives: same types, same methods, same grants. The bundle is never the caller |
| Lazy | A member is loaded, checked and locked when a file names it in code. A comment or text does not count. A member nobody names needs no grant |
| Block words | `view Page()`, `component Card`, `routes { }` and other blocks are written bare. The file's own alias of that name wins, then the member |
| Two bundles offer the same word | The same library: no question. Different libraries: `KS_MEMBER_AMBIGUOUS`. Import the one you want under that name |
| Fences | ```` ```html ````, ```` ```css ```` and ```` ```javascript ```` stay the compiler's own unless the file imports a library as that name itself |
| The alias `web` | Reserved in the whole file (`KS_DUPLICATE`). It is no value and cannot be listed: `import "kscript/website" as web { html }` is `KS_IMPORT` |
| Bare member name | `html.escape(x)` is an error that says to write `web.html` |
| Command providers | `kscript.json` commands still need a direct import |
| Bundles in bundles | Allowed, lazily, inside the usual limits for depth and modules. A cycle is `KS_IMPORT_CYCLE` |
| A direct import beside the bundle | Allowed. Both names mean the same module |
| A library that imports a bundle | Allowed when it declares it as shared. The library is the caller of each member and needs its own delegation |

### The lock and the installed files

| File | What it records |
| --- | --- |
| `kscript.json` | Every library, the bundle included, with its own `path` and `pin`. Permissions stay on the library that uses them |
| `kscript.lock` | The bundle's file with an `exports` map (member to identity), and for each naming file one edge per member, written as `web.html` |
| A changed member or bundle | As for every library: `KS_LOCK_DRIFT`, or a run takes it when it is [your own](#one-lock-for-a-project) |
| A member named for the first time | The lock refreshes by itself. `--locked` refuses |
| [A second program](#one-lock-for-a-project) | The members it names join the lock of the project |
| The bundle's own tests | Import it by its name, `import "acme/site" as web`. Its entry file by a relative path is `KS_REEXPORT` |

`kscript tree FILE --why` shows such an edge with `via` and the bundle. The editor shows the true identity on hover and in completion.

### Why not

| Alternative | Reason |
| --- | --- |
| A manifest field that lists the members | Two places to keep in step. The entry file is what the editor, docs and `describe` read |
| Copying the names into one library | New types beside the old ones, and one caller with every permission |
| Members loaded always | Every page would compile and lock six libraries, and need `listen` for a view |
| Bare `html.escape` | A bundle update could then change the meaning of a name in your file |

### Evidence

The page in `tests/website.py` of kscript-libraries, KScript with this change, macOS arm64, medians of 41 checks, 7 peaks and 5 served runs of 300 requests.

| Measure | One import | Direct imports |
| --- | ---: | ---: |
| `check --locked` | 22.9 ms | 22.9 ms |
| Peak memory of `check` | 9,696 KiB | 9,808 KiB |
| Standalone file | 1,589,344 bytes | 1,589,344 bytes |
| Resident memory while serving | 3,296 KiB | 3,296 KiB |

Rules and refusals: [tests/library_bundles.rs](../tests/library_bundles.rs), on the VM and in standalone builds. Security review: [the guard](security.md#members-of-a-bundle).
