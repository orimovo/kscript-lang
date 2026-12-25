# Start a project and generate code

These examples use the developer CLI. A project's entry is `main` in `kscript.json`, else `main.kscript`.

## Choose a project

Choose a new directory. The CLI uses the local library catalogue and needs no network connection.

| Command | What you get |
| --- | --- |
| `kscript make app invoice` | A command-line application with a typed user, a greeting and a test |
| `kscript make app site --web` | An HTTP listener with a page, reusable components and a data file |
| `kscript make app billing --api` | An invoice API with a health endpoint and request validation |
| `kscript make app accounts --fullstack` | An invoice service with server-rendered HTML and JSON routes |
| `kscript make app tracker --issues` | An issue tracker with sign-in, SQL, a job and a component that also updates in place |
| `kscript make lib acme/pricing pricing` | A library with its own manifest and exported function |

For example, try the full-stack project in a terminal.

```sh
kscript make app accounts --fullstack
cd accounts
kscript check --locked
kscript test
kscript serve --port 8080 --locked
```

Open [the page](http://127.0.0.1:8080/) or [the invoice API](http://127.0.0.1:8080/api/invoices/1?seats=3). The CLI listens only on the address you granted. Review the generated README for routes and permissions before exposing a service.

### The issue tracker

⚠️ Unreleased. The files come from the [library example](https://github.com/orimovo/kscript-libraries/tree/main/examples/issues-web).

```sh
kscript make app tracker --issues --dry-run
kscript make app tracker --issues
```

| Step | Behaviour |
| --- | --- |
| `--dry-run` | Lists every file and writes nothing. Put it last. Only this starter has it |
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
| `"name:string(unique)"`, `"secret:hidden string"` | As in a [model](language.md#models) |
| `size:Size` | A type of the project. The command writes its import |

`model`, `type`, `request`, `component`, `view`, `event`, `error` and `config` take fields, at most 64.

| Without | What happens |
| --- | --- |
| Fields, at a terminal | The command asks for one field on each line. Enter ends the list |
| Fields, in a script, in CI or with `--json` | Nothing is asked. You get the sample file |
| A name, in a script | An error with an example |

The fields of a model become columns, so their names have small letters, digits and `_`, such as `per_page`.

`--dry-run` shows the files and lines and writes nothing. A word that does not fit is named in the error, and then nothing is written either. No command writes over a file.

`kscript make error CardRefused reason:string --status 402` writes the [status](language.md) that a route answers with.

## A model with everything around it

Unreleased. It needs the next library catalogue.

```sh
kscript make model Author name:string
kscript make model Book title:string "pages:int = 100" "price:float?" author:Author --all
kscript lock
kscript lock --env dev
kscript lock --tests
kscript test --service "$PWD/kscript-services" --temp-data
```

`kscript-services` is the [program that holds the database](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md). The test makes its own data and throws it away. To see the pages of your own database, run `kscript db migrate`, the seeder and `kscript serve`, each with the same `--service`. The command prints these lines too.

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
| Who may change rows | ⚠️ Anyone, until you write it into the policy. The command and the file say so. When a file of the project imports `kscript/auth`, adding, changing and deleting need a signed-in user. Ownership is never checked |
| What a request may set | ⚠️ Every field of the model that is not `hidden`, also one such as `admin`. They are listed in `BookInput`, in the controller. Take out what only you decide |
| `hidden` fields | Not taken from a request and not in an answer. One without a default stops the command |
| The list, `GET /books` | It asks no policy and shows every row |
| Seeder | Adds one example book, and nothing when the table has rows |
| Together or not at all | Every file is compiled in a copy of the project first. If one cannot be written, the others are taken back |

### Missing libraries

A project without `kscript/orm` gets nothing written. The command lists the libraries and the rights they need, such as `kscript/orm needs service`. At a terminal it asks, and Enter means no. In a script add `--add`. It then does what [`kscript lib add`](packages.md) does and allows the listed rights in `kscript.json`, no others.

A [lock](packages.md#one-lock-for-a-project) is refreshed when the new files bring no library and no right, and every library is still the one in the lock. Otherwise the command prints the `kscript lock` line for you to run.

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
| `--to books.cover` | The function `cover` in `controllers/books.kscript`. If it is not there, it is added with the parameters of the path |
| `--view About` | A view whose parameters all have a default |
| `--resource pens` | Every standard handler that `controllers/pens.kscript` has |
| `--method post` | `get` when left out |
| `--api` | `routes/api.kscript`, below `/api`. Else `routes/web.kscript`. A program that lists one route file uses that one |
| New route file | Also listed in the `bootstrap` block of the program |
| Policy | A model with a policy gets `->can(…)` for its route. A policy without that function stops the command, and `--resource` is refused, because it asks no policy |
| No policy | The command says that anyone can send the request, when it is not a `get` |

The line goes to the end of the `routes` block. Every other byte of the file stays as it was. The command refuses a route that an earlier one would answer, and says which line that is. If the file has no `routes` block or two of them, the error says which line goes where.

## Generate routes and environments

Use a development build and matching catalogue. New API and full-stack projects include a public [text route](packages.md#text-routes) at `/ping`. The entry receives each request once. It passes the request into the block for `/ping` and uses the existing dispatcher for HTML and JSON.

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

## Customise a template

Run `kscript make templates component` to copy the built-in component into `_templates/component.kscript`. Edit it, review the changes and try `kscript make component AccountCard --dry-run`. The substitutions are `{{Name}}` for `AccountCard`, `{{name}}` for `accountCard`, `{{file}}` for `account-card` and `{{fields}}` for the fields that were typed. Templates can change source text. The CLI decides the output path and does not execute templates or overwrite files.

Use `kscript make --list --json` to build an editor picker from the installed CLI. In the IDE extension, **KScript: Make** uses that list and opens the resulting file. See [editor setup](install.md#flowide-desktop).
