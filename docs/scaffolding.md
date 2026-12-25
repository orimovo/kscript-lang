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
| `kscript make app my-notes --desktop` | A window with a counter and a menu, ready for `kscript build --app` ([windows](desktop.md)). Unreleased: an older catalogue answers `KS_CATALOG` |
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

`kscript make window Notes` writes a [window](desktop.md) to run with `kscript windows/notes.kscript`. `kscript make component NoteCard --for window` writes a component that draws itself in one. Both name the packages that the project still needs.

Open `_components/invoice-card.kscript` and import the component in a page as needed. Generators leave permissions and dependencies unchanged. The deployment command discovers generated environment files automatically. Inspect each file before use. The generators produce source code. For example, generating a job creates its data and state transitions. It does not start a background worker. `kscript make schedule` takes no name: it writes the one `schedule.kscript` that [`kscript schedule`](scheduling.md) runs.

The guard checks whether a verified subject owns a record. The middleware turns a policy decision and public failure status into a typed guard. Wire them into the [middleware pipeline](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-middleware) before the controller runs. Scope database writes to the same identity.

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

Run `kscript make templates component` to copy the built-in component into `_templates/component.kscript`. Edit it, review the changes and try `kscript make component AccountCard --dry-run`. The three substitutions are `{{Name}}` for `AccountCard`, `{{name}}` for `accountCard` and `{{file}}` for `account-card`. Templates can change source text. The CLI decides the output path and does not execute templates or overwrite files.

Use `kscript make --list --json` to build an editor picker from the installed CLI. In the IDE extension, **KScript: Make** uses that list and opens the resulting file. See [editor setup](install.md#flowide-desktop).
