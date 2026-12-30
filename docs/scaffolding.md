# Start a project and generate code

These examples use the developer CLI. A project's entry is `main` in `kscript.json`, else `main.kscript`.

## Line ends

Git for Windows turns LF into CRLF unless a project says otherwise. A new project has `* text=auto eol=lf` in `.gitattributes`. A template keeps its own file and gets that line when it has not got it.

A lock reads CRLF as LF, so a checkout with CRLF keeps its locks. A lone CR and any other difference still count. CRLF inside a string of several lines is therefore no drift either, though such a string then prints other bytes. Signed and pinned libraries stay exact: a copy in the project whose line ends Git changed is refused, and the message says how to get it back. A project made before this adds the line by hand. `lib add`, `lib update` and `lib vendor` also write `-text` for the folders of the library copies they make, such as `libraries/** -text`, after any line that names every file, so Git leaves those bytes alone.

## Choose a project

Choose a new directory. The CLI uses the local library catalogue and needs no network connection.

| Command | What you get |
| --- | --- |
| `kscript make app shop --api` | An API that saves notes in a database, with sign-in, notes that belong to whoever wrote them, a migration and tests. `--no-auth` leaves sign-in out and adds a policy instead |
| `kscript make app shop --fullstack` | The same, and a page with a form |
| `kscript make app invoice` | A command-line application with a typed user, a greeting and a test |
| `kscript make app site --web` | An HTTP listener with a page, reusable components and a data file |
| `kscript make app my-notes --desktop` | A window with a counter and a menu, ready for `kscript build --app` ([windows](desktop.md)). Unreleased: an older catalogue answers `KS_CATALOG` |
| `kscript make app tracker --issues` | An issue tracker with sign-in, SQL, a job and a component that also updates in place |
| `kscript make lib acme/pricing pricing` | A library with its own manifest and exported function |

Each application also gets a `.gitignore`, a `.gitattributes` that keeps [line ends LF](#line-ends), a `Makefile` with its check, test and start commands, the editor extension in `.vscode/extensions.json`, and `AGENTS.md` with `CLAUDE.md` for assistants. `kscript make app .` makes it in the current folder, which may hold `.git` and nothing else.

### A site that saves

Unreleased. It needs the next library catalogue.

```sh
kscript make app shop --fullstack
cd shop
kscript test --service local
kscript serve --service local
```

Open <http://127.0.0.1:8000/sign-up>, make an account and write a note. It is yours: every query asks for the rows of the signed-in person, so another account does not find it. It is still there after a restart.

| Part | Detail |
| --- | --- |
| `--service local` | A [local database](queues.md#the-local-queue) in `.kscript/services`, with the `kscript-services` program beside `kscript` |
| `kscript serve --service local` | Runs new migrations first and prints their names. If one fails, nothing starts and the message names it. Any other service is never migrated by `serve`: use `kscript db migrate` |
| `README.md` of the project | The commands and what each file is for |
| `auth.kscript` | The pages of [`kscript make auth`](auth.md#the-pages-of-kscript-make-auth) |
| `kscript.json` | `kscript/orm` gets `service` and `handlers`, so that it may call the functions of this application with its rights |
| ⚠️ With `--no-auth` | A `policies/note.kscript` in place of sign-in. Nobody can add, change or delete notes until you write there who may |

### Choose the parts

```sh
kscript make app shop --api --database postgres --cache --port 8123
kscript make app shop --fullstack --docker --deploy server
```

With only a directory, a terminal asks for each part. Enter takes the first answer, which is the command-line application. A script, CI and `--defaults` never ask.

| Flag | Without it | What it adds |
| --- | --- | --- |
| `--database sqlite` | This one | A model, its migration and a controller, with sign-in or a policy |
| `--no-auth` | Sign-in | No accounts. A policy says who may change the notes |
| `--database postgres` | | The same, and `.env` with a new password that only you can read |
| `--database mysql`, `mariadb` | | As PostgreSQL, with [MySQL or MariaDB](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-sql#mysql-and-mariadb) beside the project and a second password for its administrator |
| `--database none` | | One route that needs no database |
| `--cache` | No cache | `lib/cache.kscript`, a [cache](cache.md) that every process shares |
| `--port 8123` | 8000 | [`http.port`](settings.md#the-port-of-a-site) in `kscript.json` |
| `--docker`, `--deploy server` | Neither | The files of [Docker and deployment](#docker-and-deployment) |
| `--dry-run` | | Shows every file and writes nothing |

- These flags need `--api` or `--fullstack`. A value that does not exist is an error with the list.
- The directory must be new or empty. If one file cannot be written, none is left. A new directory gets its name when all files are in it, so a command that is killed leaves no half project there.
- MySQL and MariaDB need a library catalogue with `kscript/orm` and `kscript/server` for them.
- `--database none` has no sign-in: there is nowhere to keep the accounts.

### PostgreSQL on your machine

```text
DATABASE_URL=postgresql://app@127.0.0.1:5432/shop?sslmode=disable
DATABASE_PASSWORD=...
```

```sh
kscript serve --service local \
  --docker "$(realpath "$(command -v docker)")" --pass-env DATABASE_PASSWORD
```

This starts [PostgreSQL in Docker](packages.md#databases-and-other-services) with the password in `.env`, runs new migrations and starts the project. With a server of your own, write its address in `.env` and `external: true` in `environments/local.kscript`. `--service local` uses the database that `DATABASE_URL` names, and says so when that changes. It takes a PostgreSQL, MySQL or MariaDB server on this machine only, and a `mysql://` or `mariadb://` address without options.

A MySQL or MariaDB project is the same, with `mySql` or `mariaDb` in its environment and a second password, `DATABASE_ROOT_PASSWORD`, for the administrator of the server.

| Refused | Why |
| --- | --- |
| A host that is not `127.0.0.1` or `::1` | `serve` changes tables, so it stays on this machine |
| A `.env` that others can read | Run `chmod 600 .env` |
| A `.env` that is a link | Nobody notices which file it names |
| Other words after `?` than `sslmode`, `connect_timeout` and `application_name` | One can name another host, or hold a password that is shown |
| `.env` on Windows | Give a `kscript-services` of your own with `--service FILE` |

### The issue tracker

⚠️ Unreleased. The files come from the [library example](https://github.com/orimovo/kscript-libraries/tree/main/examples/issues-web).

```sh
kscript make app tracker --issues --dry-run
kscript make app tracker --issues
```

| Step | Behaviour |
| --- | --- |
| `--dry-run` | Lists every file and writes nothing |
| Create | Refuses an existing directory. Contacts no database and enables no deployment |
| Grants | Names `--service` and `--public`, which the project needs to run. It gives none. It also lists what the generated `kscript.json` allows: packages with `service` or `listen`, and the `http` entries |
| Next | `kscript check --locked` and `kscript test` work offline. The generated README lists the setup for accounts and the database |

## Set the application entry

An application can combine top-level statements with one `fn main()`. The top-level statements run first. The runtime calls the root function once, with [the words typed after the file's name](language.md#script-arguments) if it has parameters. Leave out the function for a short script.

```kscript
fn main() {
    let user: handle = "@Joan"
    echo "Hello {user.name}"
}
```

Save this file as `start.kscript` next to the following `kscript.json`.

```json
{
  "schemaVersion": 1,
  "main": "start.kscript",
  "dependencies": {}
}
```

An explicit filename takes precedence. With the developer CLI, `kscript`, `kscript run`, `kscript check`, `kscript lock` and `kscript build --out app` can use the nearest project's entry. Supply a directory with `kscript run ./invoice` to use that directory. A configured entry must be a sibling script. A missing or invalid configured file is an error. Without a setting the CLI looks for `app.kscript`, `main.kscript`, `index.kscript` and `web.kscript` in that order. `kscript serve` uses the same entry. An `app.kscript` usually holds an `app { … }` block that lists the route files.

Use `kscript --help` for help without starting a program. Use a trusted directory when invoking `kscript` without arguments. The minimal production CLI requires an explicit file. Imported functions named `main` do not start another application.

## Generate a file

From the root of a project run the following commands. The list includes each type's purpose and destination pattern.

```sh
kscript make --list
kscript make component InvoiceCard --dry-run
kscript make component InvoiceCard
kscript make model Invoice,Customer
kscript make guard InvoiceOwner
kscript make middleware Access
kscript make test Invoice
kscript make schedule
kscript test
```

`kscript make window Notes` writes a [window](desktop.md) to run with `kscript windows/notes.kscript`. A [component](components.md) can be made for each place that shows it:

| Command | The component |
| --- | --- |
| `kscript make component NoteCard` | Markup for a page, with state and one action |
| `kscript make component NoteCard --for window` | Draws itself in a window |
| `kscript make component NoteCard --for terminal` | Draws itself in a terminal |
| `kscript make component NoteCard --for document` | Draws itself in a document |

`make page`, `layout`, `view` and `partial` write [typed views](blocks.md#typed-views), which escape every value. Each command names the packages that the project still needs.

Open `_components/invoice-card.kscript` and import the component in a page as needed. Generators leave permissions and dependencies unchanged, unless you say yes to [libraries that are missing](#missing-libraries). The deployment command discovers generated environment files automatically. Inspect each file before use. The generators produce source code. For example, generating a job creates its data and state transitions. It does not start a background worker. `kscript make schedule` takes no name: it writes the one `schedule.kscript` that [`kscript schedule`](scheduling.md) runs.

The guard checks whether a verified subject owns a record. The middleware turns a policy decision and public failure status into a typed guard. Wire them into the [middleware pipeline](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-middleware) before the controller runs. Scope database writes to the same identity.

## Write the fields in the command

Type the fields after the name, as you would write them in a file. Put quotes around a word with a space, `?`, `(` or `<`.

```sh
kscript make type Address street:string "city?:string"
kscript make request NewBook title:string "pages?:int"
kscript make event BookLent book_id:int
kscript make error CardRefused reason:string
kscript make config Shop "perPage:int = 20"
kscript make enum Size --values small,medium,large
kscript make module Prices --functions subtotal,total
```

The first command writes `types/address.kscript`:

```kscript
export struct Address {
    street: string
    city?: string
}
```

| Word | Means |
| --- | --- |
| `title:string` | A field that must be there |
| `"pages:int = 1"` | A default |
| `"city?:string"` | May be left out. A model has no such fields: write `"city:string?"` |
| `"name:string(unique)"`, `"secret:hidden string"` | As in a [model](database.md#models) |
| `size:Size` | A type of the project. The command writes its import |

`model`, `type`, `request`, `component`, `view`, `event`, `error` and `config` take fields, at most 64.

| Without | What happens |
| --- | --- |
| Fields, at a terminal | The command asks for one field on each line. Enter ends the list |
| Fields, in a script, in CI or with `--json` | Nothing is asked. You get the sample file |
| A name, in a script | An error with an example |

The fields of a model become columns, so their names have small letters, digits and `_`, such as `per_page`.

`--dry-run` shows the files and lines and writes nothing. A word that does not fit is named in the error, and then nothing is written either. No command writes over a file.

`kscript make error CardRefused --status 402` writes the [status of the request](errors.md#tell-a-visitor-of-a-site) that ends with this error.

## Make a type from JSON

Another program sends JSON with its own names. Save one answer as a file in the project, such as `data/repo.json`:

```json
{
    "name": "kscript",
    "stargazers_count": 12,
    "owner": { "login": "kyle", "site_admin": true },
    "topics": ["language"]
}
```

```sh
kscript make type Repo --sample data/repo.json
```

This writes `types/repo.kscript`:

```kscript
export struct RepoOwner {
    login: string
    siteAdmin: bool
}

export json RepoOwnerApi for RepoOwner {
    siteAdmin: "site_admin"
}

export struct Repo {
    name: string
    stargazersCount: int
    owner: RepoOwner
    topics: list<string>
}

export json RepoApi for Repo {
    stargazersCount: "stargazers_count"
    owner: RepoOwnerApi
}
```

Read an answer with `text->parseJson(RepoApi)`, or [a request](http.md#json-with-other-names) with `->reads(RepoApi)`.

| In the sample | Becomes |
| --- | --- |
| A list at the top | The type of one item. Read it with `parseJson([RepoApi])` |
| A key that some items do not have | `note?: string` |
| `null` in some items | `note: string?` |
| Only `null`, an empty list, or a number here and a text there | `any`, and the command names the place. Write the type yourself |
| An object with more than 256 keys, one for each customer for example | `map` |
| Two keys with one name, such as `user_name` and `user-name` | `userName` and `userName2`, and the command says so |

⚠️ The types say only what the sample shows. `12` gives `int`, so use a sample with `12.5` where fractions are possible.

The sample is a file of the project, at most 1 MiB and 32 levels deep. No value of it is written or printed. Its keys are. The command does not use your own [template](#customise-a-template).

## A model with everything around it

Unreleased. It needs the next library catalogue.

```sh
kscript make model Author name:string
kscript make model Book title:string "pages:int = 100" "price:float?" author:Author --all
kscript lock
kscript lock --env dev
kscript lock --tests
kscript test --service local
```

`kscript-services` is the [program that holds the database](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md). The test makes its own data and throws it away. To see the pages of your own database, run `kscript db migrate`, `kscript db seed` and `kscript serve`, each with the same `--service`. The command prints the lines that fit your libraries.

| Flag | File | On its own |
| --- | --- | --- |
| | `models/book.kscript` | |
| `--migration` | `database/migrations/0001_create_tables.kscript` | `kscript db make` |
| `--policy` | `policies/book.kscript` | `kscript make policy Book --model Book` |
| `--controller` | `controllers/books.kscript`, `tests/books.test.kscript` and five routes | `kscript make controller Books --model Book` |
| `--seeder` | `database/seeders/books.kscript` | `kscript make seeder Books --model Book` |
| `--component` | `_components/book-card.kscript` | `kscript make component BookCard --model Book` |
| `--all` | All of them | |

`author:Author` names another model of the project. It becomes the column `author_id` and the relation `author`. Write `"author:Author?"` when a book may have none. A list such as `books:list<Book>` is refused, because the other table holds the ID.

| Route | Handler | Answer |
| --- | --- | --- |
| `GET /books` | `index` | 20 books a page, with `?page=2` for the next |
| `GET /books/:book` | `show` | The book, or 404 |
| `POST /books` | `store` | 201 and the book. 422 names the fields that do not fit |
| `PUT /books/:book` | `update` | The book. A field that has a default or may be null can be left out and stays as it is |
| `DELETE /books/:book` | `destroy` | 204, or 409 while another row points to it |

| Safety | Rule |
| --- | --- |
| Who may change rows | ⚠️ Nobody, until you write `=> true` or a rule of your own into the policy. The command and the file say so. When a file of the project imports `kscript/auth`, adding, changing and deleting need a signed-in user. Ownership is never checked |
| What a request may set | ⚠️ Every field of the model that is not `hidden`, also one such as `admin`. They are listed in `BookInput`, in the controller. Take out what only you decide |
| `hidden` fields | Not taken from a request and not in an answer. One without a default stops the command |
| The list, `GET /books` | It asks no policy and shows every row |
| Seeder | `kscript db seed` runs it. It adds one example book, and nothing when the table has rows |
| Together or not at all | Every file is compiled in a copy of the project first. If one cannot be written, the others are taken back |

### Missing libraries

A project without `kscript/orm` gets nothing written. The command lists the libraries and the rights they need, such as `kscript/orm needs service`. At a terminal it asks, and Enter means no. In a script add `--add`. It then does what [`kscript lib add`](packages.md) does and allows the listed rights in `kscript.json`, no others.

A [lock](packages.md#one-lock-for-a-project) that the project has is written again for the new files. When that fails, the command prints the `kscript lock` line for you to run.

## Add a route

```sh
kscript make route /books/:book/cover --to books.cover
kscript make route "/loans/:id<int>" --to loans.show
kscript make route /about --view About --name about
kscript make route /pens --resource pens
kscript make route /health --to health.show --api
```

| Part | Detail |
| --- | --- |
| Path | `:book` gives the handler a `Book` when the project has that model, else text. `:id<int>` gives a number |
| Nothing but the path | `/books/:book/cover` is `books.cover`, `GET /books` is `books.index`, `POST` is `store`, `PUT` is `update`, `DELETE` is `destroy` and `/books/:book` is `show` |
| `--to books.cover` | The function `cover` in `controllers/books.kscript`. If it is not there, it is added with the parameters of the path |
| `--view About` | A view whose parameters all have a default |
| `--resource pens` | Every standard handler that `controllers/pens.kscript` has |
| `--method post` | `get` when left out. Also `options` and `any` |
| `--api` | `routes/api.kscript`, below `/api`. Else `routes/web.kscript`. A program that lists one route file uses that one |
| New route file | Also listed in the `bootstrap` block of the program |
| Policy | A model with a policy gets `->can(…)` for its route. A policy without that function stops the command, and `--resource` is refused, because it asks no policy |
| No policy | The command says that anyone can send the request, when it is not a `get` |

The line goes to the end of the `routes` block. Every other byte of the file stays as it was. The command refuses a route that an earlier one would answer, and says which line that is. If the file has no `routes` block or two of them, the error says which line goes where.

## Generate routes and environments

Use a development build and matching catalogue. New API and full-stack projects answer `/api/health` with a public [text route](packages.md#text-routes).

In one of these projects, generate a **separate entry** for a public status endpoint.

```sh
kscript make route Status
kscript serve status.routes.kscript
```

Visit [the status endpoint](http://127.0.0.1:8000/status) for `Hello Status`. The entry gets its own list in the [lock of the project](packages.md#one-lock-for-a-project). To add the endpoint to the application, copy the handler and its route into `routes/site.kscript`.

To generate a [Docker target](packages.md#environment-and-deployment-commands), start in a project without a staging target.

```sh
kscript lib add kscript/docker
kscript make env Staging
kscript deploy --list
kscript deploy --env staging --plan
```

For a [named environment](packages.md#named-run-environments), add `kscript/run` with `kscript lib add kscript/run` before generating the file. With both packages pinned, the built-in template creates `environment staging` with a typed `build` function. Inspect its runtime with `kscript run --env staging --plan` and the Compose command with `kscript deploy --env staging --plan`. Installing Docker alone keeps the direct registration. Names containing hyphens also use a direct registration because they cannot be identifiers.

Review `environments/staging.kscript` and replace its placeholder image digest before deployment. The generated block registers the name `staging`. Run `kscript deploy --lock` after reviewing the inputs. Refresh any application locks affected by the manifest change.

## Docker and deployment

Unreleased. It needs the next library catalogue.

```sh
kscript make docker
kscript make deploy --to server
```

Each command writes one file in `environments/`, asks before it adds a library, and prints what to fill in and the next commands. A project made with `--docker` or `--deploy` has the same files.

```text
Created  database/migrate.kscript
Created  environments/production.kscript
Next:
  kscript lock database/migrate.kscript
  kscript deploy --lock
  kscript deploy --env production --plan
```

| Target | What runs | The database |
| --- | --- | --- |
| `kscript make docker` | [Compose](https://github.com/orimovo/kscript-libraries/blob/main/providers/kscript-docker/README.md) builds the image on this machine and starts it | SQLite in a volume, or the database server beside it |
| `--to server` | Builds and pushes the image, then your [server](https://github.com/orimovo/kscript-libraries/blob/main/providers/kscript-server/README.md) starts it over SSH | SQLite in a volume, or the database server beside it |
| `--to fly` | An image that you pushed, on Fly | Not a part of it |
| `--to kubernetes` | An image that you pushed, in a cluster | Not a part of it |
| `--to systemd` | A release that lies on your server | Not a part of it |

- Without `--to` a terminal asks, and a script gets `server`.
- The image holds the program, its migrations and `kscript-services`. The migrations run before the program at each start, and a failed one keeps it from starting.
- The health check asks `/health` or `/api/health`, when the project has that route.
- The files hold names of variables, never a value. `make` connects to nothing and deploys nothing.
- An environments file that exists is never changed without `--force`.
- `--redis` or `--valkey` starts one beside the application for jobs and shared values, and `--storage` starts RustFS for files. Both work with `docker` and `server`. `make docker` writes the Redis password to `.secrets`. A server makes its own.
- `--force` writes a file of a target anew.
- ⚠️ Fill in the two SHA-256 sums that the command names. A build stops at a sum that does not fit.
- ⚠️ The command names each policy that still lets anyone change the data, and each file in `routes/` with a changing route that asks no policy. It reads the text and tries nothing, so a rule that is wrong in another way is not seen.
- The first of these commands also writes `environments/local.kscript`, so that `kscript serve` still knows which environment you mean.
- A database server beside the application has passwords that nobody types. A server makes its own. For Docker on this machine `make docker` writes `.secrets/DATABASE_PASSWORD`, and for MySQL and MariaDB `.secrets/DATABASE_ROOT_PASSWORD`, if `.gitignore` names `.secrets/` and only you can open that folder. Otherwise it says what to type.
- Not written yet: backups, and Caddy as a container. The server file shows the lines for a Caddy of your own.

## Generate settings

```sh
kscript lib add kscript/settings@rc
kscript make config Shop
kscript env main.kscript
```

| File | Holds |
| --- | --- |
| `config/shop.kscript` | `export settings Shop { .. }` with [typed settings](settings.md). Import it and read `Shop.port` |
| `.env.example` | The names of the variables, without values. An existing file stays as it is |

Without `kscript/settings` in the project the file holds a plain interface with default values. Each new project has a `.gitignore` that keeps `.env` files out of the repository, except `.env.example`.

## Your own project template

```sh
kscript make app my-shop --template ../skeleton
```

The new folder gets the files of yours, and the command lists each one. `--dry-run` lists them and writes nothing. `{{Name}}`, `{{name}}` and `{{file}}` in a file or its name become `MyShop`, `myShop` and `my-shop`. Hidden files other than `.gitattributes`, `.gitignore`, `.dockerignore`, `.env.example` and `.vscode` stay behind, so no `.env` is copied, and links and build output do too. A template is a folder on your machine: nothing is downloaded and nothing runs. It holds text files, 2,000 and 16 MiB at most.

## Your own kinds of file

A file in `_templates/` whose first line says where to write is a kind of its own. `_templates/report.kscript`:

```text
// make: reports/{{file}}.kscript
echo "{{Name}} by {{who}}"
```

`kscript make report Weekly --who Ann` writes `reports/weekly.kscript`. `{{Name}}`, `{{name}}` and `{{file}}` come from the name, and every other word from a flag of that name. There are no conditions or loops, nothing runs, and the file stays inside the project.

## Flags of the built-in kinds

| Flag | For | What it does |
| --- | --- | --- |
| `--force` | Every kind | Writes over files that are there |
| `--dir app/models` | Every kind with a name | Puts the file there. `"paths": {"models": "app/models"}` in kscript.json does so every time |
| A name such as `admin/User` | Every kind with a name | Puts the file in that folder |
| `--timestamps`, `--soft-deletes` | `model` | The library keeps the times |
| `--form` | `component --model` | A form that changes one row. It asks no policy |
| `--message`, `--extends` | `error` | Its message, and the error it is a kind of |
| `--min`, `--max` | `native` | The length of the text |
| `--subject`, `--vars name,day` | `mail` | The subject, and a field for each name |
| `--title`, `--layout` | `markdown` | The front matter |
| `--template article\|report\|new` | `document` | How the document starts |

`job` takes fields, and `const` takes `"size:int = 10"`. `kscript help make model` lists the flags of one kind.

## Customise a template

Run `kscript make templates component` to copy the built-in component into `_templates/component.kscript`. Edit it, review the changes and try `kscript make component AccountCard --dry-run`. The substitutions are `{{Name}}` for `AccountCard`, `{{name}}` for `accountCard`, `{{file}}` for `account-card` and `{{fields}}` for the fields that were typed. Templates can change source text. The CLI decides the output path and does not execute templates or overwrite files.

Use `kscript make --list --json` to build an editor picker from the installed CLI. In the IDE extension, **KScript: Make** uses that list and opens the resulting file. See [editor setup](install.md#flowide-desktop).
