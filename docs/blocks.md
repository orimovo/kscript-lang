# Typed blocks from libraries

How a library reads a fenced block, and what a project gets from one. The rest of the language is in [Language and calls](language.md).

A direct import can expose a block by exporting an ordinary function named `block`. For example, save this file as `badge.kscript`.

```kscript
export interface Badge { title: string, visible: bool }

export fn block(title: string, visible: bool = true): Badge {
    return {title: title, visible: visible}
}
```

Save this caller beside it as `main.kscript` and run `kscript main.kscript`. It prints `Ready`.

```kscript fragment
import "./badge.kscript" as tag

let badge = tag {
    title: "Ready",
    visible: true
}
if badge.visible => echo badge.title
echo badge == tag.block(title: "Ready")
```

The parser translates `tag { title: "Ready" }` to `tag.block(title: "Ready")`. The alias determines which direct import supplies the function. Renaming the alias changes the spelling of the block. The same rule lets [the providers library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-providers) offer `environment { name: "stage", kind: "site", port: 9090 }` when imported as `environment`. Both `environment` and `block` remain ordinary identifiers.

- Put the opening brace on the same line as the alias. Supply at least one `label: expression` field. Separate fields with commas. A trailing comma is allowed. Use explicit values for flags, including `visible: false`.
- The first field distinguishes a call from a statement body. `if ready {}`, `while ready {}` and `for item in items {}` keep their meaning. For a function requiring no arguments, use `tag.block()`.
- Fields evaluate once in source order. The [ordinary call rules](language.md#calls-are-a-language-feature) check names, types, defaults and alternatives. A field can take a nested block or a typed interface. Checking or formatting the caller never runs the library. Locks, visibility and host grants apply exactly as for the qualified call.
- The explicit call with named arguments stays valid.

The [block tests](../tests/typed_blocks.rs) cover both execution paths, invalid fields, editor suggestions and denied host access.

## Blocks with children

A library can export an interface and a `block` function returning it. The arguments in parentheses initialise the block. Each child must be an exported function from that library whose first required parameter is `self` of the same interface type and whose result is also that type. The compiler supplies `self` and checks the remaining arguments as ordinary calls. The words `routes`, `environment` and `get` have no special meaning outside their imports.

For example, after adding `kscript/providers`, use this setup in a development script. Each call receives the preceding result. The block returns the final setup.

```kscript
import "kscript/providers" as environment

let site = environment(name: "staging", kind: site) {
    run(entry: "web.kscript", port: 8081)
    check(path: "/up", every: 60)
}
echo site.port == 8081 and site.health.every == 60
```

For a selection block such as [routes](packages.md#text-routes), the library also exports three functions. Given a state type `S`, a handler value type `V` and a result type `R`, their signatures are `matches(self: S): bool`, `handle(self: S, value: V): R` and `finish(self: S): R`. A library can add an optional `handleText(self: S, value: string): R` beside `handle`. The compiler then picks one hook for each handler from its static result: text (`string`, a refinement of it or a native text type such as `email`) binds `handleText`, anything else is checked against `V` and binds `handle`. A handler cannot mix the two, whichever return comes first, and a nullable or union result is never text. Without `handleText` every handler binds `handle`, exactly as before. These hook names and `block` are reserved for the protocol within this scope.

The compiler calls each child in order and tests its returned state with `matches`. On the first match it executes that handler body and passes its return value to `handle`. A handler's `return` leaves only that handler. Later children and their arguments are skipped. If no child matches, `finish` receives the last state. Handlers can use enclosing locals. The compiler emits direct calls and branches for both backends. See [the scoped call tests](../tests/typed_blocks.rs).

A selection library can also export `fail(self: S, err: map): R`, with the same `R` as `handle`. A catchable failure that escapes the selected handler then goes to `fail` instead of leaving the block. `err` is the value `catch as err` would bind, so `?? throw NotFound "No book"` reaches `fail` with `err.type == "NotFound"`. The compiler also sets its entry `#answer`: `{status, exposed}` of a [declared error](language.md#typed-payloads) that names a status, and `null` for anything else, whatever the failure claimed. A guard of `->use`, `->can` or a group that throws goes to `fail` in the same way, and neither the handler nor a later guard runs. A `catch` inside the handler runs first. A value of the run that [does not fit its type](language.md#fatal-failures) is such a failure, so `fail` takes it. [Fatal failures](language.md#fatal-failures), `KS_STEP_LIMIT` among them, never reach `fail`, and a failure raised by `fail` itself leaves the block. A wrong signature reports `KS_SIGNATURE` at the first handler. The `fail` tests in [typed blocks](../tests/typed_blocks.rs) cover both backends. This is the F9 experiment of elegant blocks.

## Library-defined contracts

A block library describes its grammar with exported KScript functions. The compiler reads the signatures without executing the library. The [schema example](../examples/blocks/main.kscript) imports a [local module](../examples/blocks/model.kscript). Run it with `kscript examples/blocks/main.kscript`.

```kscript fragment
import "./model.kscript" as model

model User(with: SoftDelete) {
    username: handle,
    password: Password,

    fn primaryKey() => "username"
    fn onLazyLoad() {
        echo "User schema ready"
    }
}

echo User.columns["username"]
```

A library opts into names through the first parameter of `block`. A required `name: string` requires a name. A default such as `name: string = "Anon"` also allows anonymous calls. Without that parameter the block is anonymous, so `routes api(middleware) { ... }` is rejected. The name supplies the first argument and binds the completed value as a local constant. An explicit argument such as `environment(name: "staging")` also supplies the name without introducing a binding. Both `model User` and `model user` are valid. The remaining arguments follow ordinary rules for flags, defaults, named alternatives, enums and [refined values](native-types.md). Local bindings take precedence over bare enum words.

For a block returning an exported interface `S`, the library controls the available members.

| Export | Meaning inside the block |
| --- | --- |
| `field(self: S, name: string, typeName: Kind): S` | Accept a field such as `username: handle`. Use an enum for either argument to restrict the names or type spellings. Use `string` for an open set. |
| `field(self: S, name: string, type: FieldType): S` | Accept typed fields such as `title: Title`, `owner: string?` or `days: int = 0`, and declare a record type. See [block-declared types](#block-declared-types). |
| `member(self: S, name: string): S` | **Experiment (F16 B), `host` builds.** Accept any `fn` child as a member, an open method set. The compiler lifts each method to the exported module function `Block.name` and calls `member` with the name only, so the library never receives a function. A block whose library has this hook binds no name of its own, and an imported module may hold it. With a typed `field` hook too, the block is a component: each method sees the fields as locals, returns only the fields it changes and is merged into the state. A page can call only those written [`action`](#component-actions) |
| `rules(self: S, terms: list<string>): S` | Called once after the fields of a record that has [`rule` lines](language.md#cross-field-rules), its composed structs' too. The terms are postfix: `.field`, `#3`, `%1.5`, `'text`, `+` for true, `-` for false and `0` for null, then the tests `==`, `!=`, `<`, `<=`, `>`, `>=`, and `&`, `\|`, `!`. `;` ends a rule. In a [`rule match`](language.md#required-fields-by-case) `?` ends the test of a line, `*field` is a field it requires and `,` ends the line. ⚠️ Text can hold any of these signs, so look at the first character |
| `requiredPrimaryKey(self: S): string` | Require one `fn primaryKey()` that returns a string. |
| `optionalOnLazyLoad(self: S)` | Accept a void `fn onLazyLoad()`. The library function supplies the fallback when omitted. |
| `group(self: S, prefix: string): S` and `leaveGroup(self: S): S` | Enter a nested group, process its children and restore the enclosing state when execution continues past the group. |
| `modifyUse(self: S, guard: Guard): S` | Allow `->use(guard)` on a leaf. Apply modifiers in order before testing for a match. |
| `guardUse(self: S, allowed: bool, …options): S` | Make `->use(check, …)` on a leaf and `use: check` on a group lazy guards. The application calls `check(context(self))` only once `matches(self)` holds and passes the decision. Group labels such as `failure:` bind to the preceding guard. `to: handler` passes the path of the route with that handler as `to: string`, and `back: false` on a route that others are sent to. A handler without a route of its own, or with a path that needs values, is `KS_ROUTE_PARAM`. Requires `matches` and `context`. A library cannot export both `modifyUse` and `guardUse` |
| `settled(self: S): bool`, `send(self: S, answer: R): bool`, `request(self: S)` | Make `->after(f)`, `group(.., after: f)` and a block's `after:` available. `f(request, answer: R): R` runs for each answer of its routes, inner before outer, and `send` writes the last one. A function of another shape is `KS_TYPE` at its name |
| `guardAsks(self: S, allowed: bool): S` | Make `->asks(check)` and `asks: check` the budget of the [`ask` lines](language.md#ask-a-model-about-a-field) of a body. Called only with `false`, before `invalid` or `refusal` gets the entry `limit`. The questions run in the application, so the library needs no grant for them |
| `ask<Word>(self: M, column: Self.Field?, values: list, except: any): bool` | On the library of a model: the word of an `ask` line, such as `askFree` for `free`. `column` is null for the key, `values` has one item for a scalar, and `except` is the key of the record that is being edited, or null. `true` passes. A throw is a failure of the server |
| `context(self: S): Context` | Supply an argument to the selected handler when it accepts a context. |
| `param(self: S, name: string): string?` and `reject(self: S, name: string): R` | Fill each named handler parameter after the context by name, then convert the text to the declared type. See [typed handler parameters](#typed-handler-parameters). |

**Guards stay in the application.** A guard hook never receives the function, so the library needs no delegation that the guard uses. Group guards run outermost first, then leaf modifiers in order. The first rejection skips later guards and the handler. Passing a precomputed `bool` reports `KS_ARGUMENT`. A non-`bool` result reports `KS_TYPE` at run time. A group parameter with a guard's label or option name reports `KS_SIGNATURE`, and a repeated guard label reports `KS_DUPLICATE`. A generic library `apply(f)` still needs every function value's delegations (see [function values](language.md#function-values-and-callbacks)).

Use lower camelCase for method and modifier names. The compiler rejects `OnLazyLoad` and `->Use`, duplicate fields and methods, unknown members and missing required methods. A method receives the completed value as `self`. Declare its remaining parameters in order with the types from the signature. The result annotation can be inferred from the contract. Method parameters are required and typed. Defaults and flags belong on the block header. A method can call module functions and read immutable snapshots of enclosing values. Capturing a local function is unsupported. See [grant checks](security.md#grants-for-library-adapters).

**A `Self` hook parameter.** A hook such as `requiredHandle(self: S, item: Self): bool` takes the record the block declares. The library calls `self->handle(data)` with plain data, as `Self` is a map inside the declaring library. The method checks the record at its entry, so a missing field, a wrong type or a broken refinement is a catchable `Type` failure (`catch Type`), naming the declared field and never the input, and the method body never runs on it.

**The library controls timing.** Declaration captures the values of referenced locals. Each call to `self->primaryKey()` or `self->onLazyLoad()` runs the corresponding body with a fresh frame. The [example loader](../examples/blocks/model.kscript) returns early for a cache hit or missing row. Only a successful first fetch invokes `onLazyLoad`. A missing required method on a plain map fails with `KS_BLOCK_METHOD`. Converting a block to data and reconstructing a map does not transfer executable methods.

An exported declaration makes a zero-argument factory. For example, a separate `policies.kscript` file can contain the following check.

```kscript service
import "kscript/http" as http
import "kscript/policy" as policy

export policy HasAnswer {
    fn allowed(request: http.Request): bool => request.body != ""
}
```

Import the file as `policies` and use `policies.HasAnswer()` to construct a fresh value. With a direct import of `kscript/policy`, call `rule->allowed(request)` for a boolean. See [grouped routes](packages.md#grouped-routes) for passing a policy to a route.

A selection block can pass a function as the last argument to a child, such as `get("/", home)`. The compiler checks the function's result against the library's `handle` parameter. Inline bodies and named handlers follow the same first-match rules. See [text routes](packages.md#text-routes) and the [contract tests](../tests/typed_blocks.rs).

### Typed handler parameters

**Experiment (F4).** When the library exports `param` and `reject`, a named handler can declare typed parameters after its context.

```kscript fragment
fn show(ctx: routes.Context, id: int): string => "book " + id->toString()
fn tagged(ctx: routes.Context, tag: slug, page: int = 1, note: string?): string { … }

routes {
    get("/books/:id", show)
    get("/tags/:tag", tagged)
}
```

| Rule | Detail |
| --- | --- |
| Source | `param(self, name)` returns the text for each parameter. `kscript/routes` reads the path segment, then the query |
| Rest of path | A final `:name*` segment names the parameter `name`. In `host` builds a literal path with `*` before the end, or on a group prefix, is `KS_ROUTE_PARAM`. Matching it is the routing library's job |
| Types | `int`, `float`, `bool`, `string`, every text-compatible [native type](native-types.md) and refinements of `int`, `string` or `handle`. Integers are canonical decimal text in 64-bit range, so `+7` and `007` reject. Booleans are `true` or `false`. Other types report `KS_TYPE` at the handler reference |
| Absent | A default applies. A nullable or optional parameter receives `null`. A required parameter rejects |
| Invalid | Text that fails conversion or a refinement rejects, even for a nullable parameter. It never raises `KS_TYPE` or `KS_OVERFLOW` |
| Reject | `reject(self, name)` answers in place of `handle`, outside any `fail` guard. The handler does not run, and a rejected value never reaches `fail`. `kscript/routes` answers 404 for a path parameter and 422 otherwise |
| Signatures | `param` must return `string?`. `reject` takes `name: string` and returns the `handle` result. Otherwise `KS_SIGNATURE` at the handler reference |
| Models | **Experiment (F15).** A [block-declared model](#block-declared-types) such as `book: Book` binds through its library's `bind(self, key: string): Self?`. `null` rejects. The record is checked against `Book`. A routes file needs no import for that: the file that declares the model imports its library. A model of a package needs both imports beside the routes or the handler. Otherwise `KS_TYPE`; a `bind` with another result is `KS_SIGNATURE` |
| Block references | A typed block header may name another block: `job Plan(queue: Reading) { … }`, or `alias.Reading` for an exported one. A referenced block is evaluated once per script: the binding is used as written, and `alias.Reading` is bound once to a hidden value that every reference shares. Inside a function the block is rebuilt where it is used, as a function cannot see script bindings. An unknown name is `KS_NAME`, a non-block `KS_TYPE`. A list works the same way, `job Digest(queues: [Reading, r.Far]) { … }`, and also declares the enum `Digest.queues` of the listed names (capitalised, no repeats, at most 256). A verb parameter typed `Self.queues`, such as `on: Self.queues? = null`, takes only one of those blocks, written as a bare word (`on: Reading` or `on: r.Far`). Another block or a variable is `KS_ENUM`. The word must also come from the module the header listed it from (an unknown alias is `KS_ENUM` too), and a local named like a listed block reads as that word; inside the library the value is its name as text. An anonymous block header such as `worker(queue: r.Far) { }` and an exported block that names another in its module work the same way. `alias.Name->method()` calls the method on the exported block, with the method's library imported by the caller. Unlike a header reference, each such call builds the block again, so keep block hooks free of effects, or keep the block once: `let reading = alias.Name()`. Not rewritten: blocks inside functions and `alias.sub.Name` |
| Guards | **Experiment (F16).** A declared lazy guard can take the same parameters after its context, as in `->can(canEdit)` with `fn canEdit(ctx: routes.Context, book: Book): bool`. They are filled before the guard runs, from path segments only, through the library's `pathParam(self, name: string): string?`. Without it, guard parameters are `KS_SIGNATURE`. A rejection skips both the guard and the handler. A model the guard binds is reused by later guards and the handler with the same parameter name, so `bind` runs once. Behind a guard that takes parameters, the handler's parameters also come from `pathParam`, never the query. When the route and its groups have literal paths, a handler parameter with no `:name` segment is `KS_ROUTE_PARAM` |
| Bootstrap | **Experiment (F17), `host` builds.** A top-level `bootstrap { routes("routes/api.kscript", prefix: "/api", use: auth) }` in the entry joins each listed file's single `routes { … }` block into one program block. Paths are literal and project-relative and names are program-wide. A `use:` guard and a `prefix:` cover the routes of their own file only, like a Laravel middleware group, so protect a path in every file that answers it |
| Resource children | **Experiment (F15).** When a library exports no function named like the child but has `export const <child>Children: string`, the child expands from that table. `resource("/books", books, key: "book")` adds one route per `action verb suffix` entry whose action `books` exports, with the `:key` segment replaced by `:book`. Without `key:`, the key is the first parameter after the context of the first keyed handler, and every keyed handler with parameters must declare it. The path and `key:` must be literals and the module must be an import. `only: [index, show]` routes those actions alone, and `except: [destroy]` all but those. `->name(books)` names each route after its action: `booksIndex`, `booksShow`, `booksUpdate`, so that `routes.url(booksShow, book: 7)` is its path. Without it the routes have no names. Other modifiers apply to every route |
| Editor | In a handler's parameter list, completion offers the `:name` segments of every route that names it, including enclosing group prefixes. `kscript check` warns `KS_ROUTE_PARAM` for a required parameter that no such path names. Both ship in developer builds only, to keep the production CLI within its size budget |

Only declared functions bind parameters. A local `fn` value with extra parameters fails to compile. Any parameter a path does not name can come from the query, including a defaulted one, so never use a defaulted parameter as an authorisation switch. Inline bodies and a library without `param` behave as before, so `ctx.params["id"]` keeps working. See the [handler parameter tests](../tests/handler_params.rs).

### Handlers by kind

**Experiment (F22), `host` builds.** A handler or guard declares only what it uses. When the block library has no `context` hook, the compiler supplies **every** parameter by its kind. First match wins.

```text
fn show(book: Book): Book => book                              // JSON 200
fn index(page: int = 1): list => Book->page(page)               // query, unguarded routes only
fn store(user: auth.User, input: NewBook): routes.Redirect {    // provider + validated body
    return routes.redirect(bookPage, id: save(input, user))     // 303
}
fn owns(user: auth.User, book: Book): bool => book.owner == user.id
```

| Parameter | Source | Hook | Failure |
|---|---|---|---|
| The `request` hook's result type | The raw request | `request(self): Request` | none |
| A type `T` whose declaring module exports `provide(request): T?`, from a library the routes module **imports** | That library, called in the application | `unauthorized(self, name)`, else `reject` | non-nullable and `null`: the hook (401 in `kscript/routes`) |
| An interface (not a model) | A form, [read by the declared types](language.md#read-a-form), else the JSON object, checked as it is | `form(self): map?`, then `input(self): map?`, `invalid(self, err: map)`, `reject` | no body: `reject`. Wrong shape: `invalid` with the path and expected type, never the value |
| A path name or block-declared model | The path (`pathParam`, `bind`) | `param`, `reject` | 404 |
| A scalar with a default or a nullable one | The query, **unguarded routes only** | `param` | 422 |
| Anything else | none | | `KS_ROUTE_PARAM` at the handler reference when the route's path is literal |

| Rule | Detail |
|---|---|
| Identity | A provider is chosen by the **declaration** of the parameter's type, never its name. A local `interface User` never reaches `auth.provide`. The routes module must import the provider's library itself, else `KS_TYPE`. The library never receives a function |
| Shared | A model or provided value that a guard supplies is reused by later guards and the handler: one `bind`, one `provide` per request |
| Guards | A guard takes the same kinds (`fn owns(user: User, book: Book)`), but never the body (`KS_ROUTE_PARAM`). Scalars are path only |
| Questions | The [`ask` lines](language.md#ask-a-model-about-a-field) of the body run last, after the other parameters are bound, whatever their order |
| One body | A handler binds at most one body parameter. Fields the interface does not declare are dropped. A library without `form` gives both kinds through `input`, and then text converts to a number in JSON too. A function `form` that takes more than the block is the library's own and no hook. A body type that shares a name with an imported provider's type is `KS_TYPE`: qualify the provider |
| Results | The declared result picks the hook: an exact `handleX(self, value: T)` (such as `handleRedirect`), `handleText` for text, `handle` for the library's response type, else `handleJson(self, value: any)` for data. A hook must return the type `handle` returns, else `KS_SIGNATURE`. An inline body such as `get("/login") { return routes.external(url) }` uses the same exact `handleX`, and every `return` in it must give one kind of result (`KS_TYPE`). ⚠️ It has no `handleJson`: a struct of your own must fit the response type, or fails with `KS_FIELD` when the route runs. Use a named handler for data |
| Older handlers | A parameter whose type is the block library's own `Context` is `KS_RENAMED`. The diagnostic carries `fix`, and the editor offers it as a quick fix. A library that still exports `context` keeps the older shape |
| Editor | In a handler's parameter list, completion offers the path names, `request` and the lowercase name of each imported provider's type |
| Production | The resolver, providers, body binding and result hooks need a `host` build. The production CLI keeps F4 behaviour |

See the [injection tests](../tests/handler_injection.rs).

### A mapped body

**`host` builds.** `->reads(Name)` reads the JSON body of a route through a [`json` mapping](language.md#json-mappings) of its body type: `post("/repos", store)->reads(RepoApi)`. Problems name the sender's keys, also those of an `ask` line. A form keeps the names of the fields.

`->reads([Name])` reads a JSON list: `post("/repos", saveAll)->reads([RepoApi])` with `fn saveAll(repos: list<Repo>)`. A problem names the item too, such as `[1].owner.login`. Without this line a handler takes no list.

| Mistake | Code |
| --- | --- |
| The handler reads no struct body, or takes a list without `reads` | `KS_ROUTE_PARAM` |
| No mapping, one for another struct, or brackets that do not fit the handler | `KS_TYPE` at the name |
| A list of a struct with `ask` lines: they are for one body | `KS_TYPE` |
| Two of them | `KS_DUPLICATE` |
| A library that does not tell a form from JSON (no `form(self)`), or reads no list (no `inputList(self): list?`) | `KS_SIGNATURE` |
| `reads:` on a group | Refused like any unknown label |

Tests: `body_mapping::`.

### A page for a refused form

**Experiment, `host` builds.** `->refused(page)` names a function of the application that shows a refused form again. The compiler calls it as it calls a guard, so the library never holds the function.

The line in the plan is `post("/books", store)->refused(bookPage)`, with `fn bookPage(form: web.Form): view.Html`. The [web chapter](web.md#show-a-refused-form-again) has the whole program.

| Refused by | What happens |
| --- | --- |
| The declared types | `refusal(self, err: map?): Form?` turns the failure into the form to show. `null` gives the answer of a route without a page, so a client that wants JSON gets it |
| A body that cannot be read | The same with `err` null. The library keeps the status, such as 413 |
| The handler: a thrown `Validation` with a list in `errors` | The same. `web.refuse` and a refused `Book->create(…)` throw one. Without `errors` it goes to `fail` |
| A guard, a path value, any other failure | No page. It answers as before |

| Rule | Detail |
| --- | --- |
| The page's parameters | The library's form once, then path segments, models, the request and provided values. What a guard or the handler bound is used again. A body is `KS_ROUTE_PARAM` |
| Its result | Markup of a view, or the library's own reply type. Plain text is `KS_SIGNATURE` |
| The reply | `handleRefused(self, form: Form, page: P)`, with the result of `handle`. `P` is `string` for markup or the library's reply. For a reply, `refusedHtml(self, markup: string): P` turns markup into one |
| `err.showable` | In every failure that reaches `invalid` or `refusal`, thrown ones too. It comes from the type of the handler's parameter |
| A failing page | Answers through `fail`. The page is called once |
| Mistakes | No body to refuse, `KS_ROUTE_PARAM`. Two pages, `KS_DUPLICATE`. A library without the hooks, `KS_SIGNATURE` |

⚠️ The page runs for a request that was refused, so nothing it shows may depend on the input being true. ⚠️ A thrown `Validation` can carry words of the application in `errors[].message`. The library shows them only for an entry with an empty `code`.

See the [form tests](../tests/typed_forms.rs).

## Block-declared types

A named block can declare a record type. The library opts in when the third parameter of `field` has the type `FieldType`, an interface it exports as `{name: string, nullable: bool, refinement: string?, default: any}`. This is the F7 experiment of elegant blocks.

```kscript service
import "kscript/orm" as model

type Title with [string] { max: 200 }

model Book(table: "books") {
    id: int,
    owner: string?,
    title: Title,
    days: int = 0
}

fn label(book: Book): string => "{book.title} ({book.days})"
fn column(c: Book.Field): string => c
echo column(title) == Book.Field.title
```

- A top-level block with a capitalised name declares `interface Book` and `enum Book.Field` in its module. `Book` also remains the block value, so `Book->find(7)` still works. A function or route handler can read `Book` too: the lowering adds a private zero-argument factory that rebuilds the same value wherever the name is not a local binding. `export model Book` exports both types, spelled `models.Book` and `models.Book.Field` by an importer. `models.Book` is also the block value wherever a value goes, as in `database.tables([models.Book])`.
- Each field type is an ordinary type annotation. An unknown type reports `KS_TYPE` at the field. A duplicate field reports `KS_DUPLICATE`. A name already used by a type reports `KS_DUPLICATE`.
- A default must be a scalar literal or an enum member of the field type, bare or qualified, or `null` for a nullable field. A column cannot start with an empty list or map: make it optional, or a relation. Other expressions report `KS_CONST`. A library whose `field` takes `typeName` rejects a default with `KS_SIGNATURE`.
- The library receives one descriptor per field: `name` is the base type (`int`, `string`, `map` and so on), `nullable`, `refinement` is the declared type as written (such as `Title`) or `null` for a core type, and `default` is the literal or `null`. A `FieldType` that declares `hasDefault?: bool` also learns whether there is one, so `= null` differs from no default. One that declares `setPrivately?: bool` learns that a field is `private set`, and one that declares `hidden?: bool` that it is hidden. The library never sees source text.
- A `FieldType` that declares `fits?: fn(any): bool` gets a check for a field whose type says more than `name` does, such as a record, a list of records or enums, or a refined type. It says whether a value, such as one read from storage, is one the field takes. A library that keeps it in a `hidden` map can still write its value as JSON.
- A block takes at most 256 fields (`KS_SYNTAX`). A block interface with its own `Field` member is shadowed by the declared enum in `Book.Field.x`, so avoid that member name. Lowercase names and blocks inside functions declare no type. Records require every field. A default is data for the library, such as a column default, not a default for the record type. An importer writes `models.Book.Field.title`, or the bare member where a `Book.Field` is expected.
- Hover, go-to-definition and type completion include the declared types. `kscript describe` lists them. See the [block tests](../tests/typed_blocks.rs) and [contract tests](../tests/contracts.rs).

## Exposed models

A route handler returns a model only when its declaration says `exposed`. The rule belongs to the model library: it has an `exposed: bool = false` parameter on `block`, as `kscript/orm` does. The two lines marked `KS_EXPOSE` are refused when a route uses them.

```kscript service
import "kscript/orm" as orm

orm User { id: int, passwordHash: string }
orm Post(exposed) { id: int, title: string }

fn post(): Post => {id: 1, title: "Hi"}          // returned
fn user(): User => {id: 1, passwordHash: "x"}    // KS_EXPOSE
fn rows(): list => User->rows(10)               // KS_EXPOSE, the list has no type
```

| Handler result, in a program that holds an opted-in library | Outcome |
| --- | --- |
| Scalar, string enum, refinement, or a struct, tagged enum or `list<T>` made only of these and exposed models | Returned |
| An unexposed model, on its own, in a list, or in a field of a struct or tagged enum | `KS_EXPOSE`, naming the model |
| An exposed model with a field that holds an unexposed one, directly, in a list or in a relation | Returned without that field. `kscript check` and the editor warn `KS_SKIPPED` at the handler, naming the field |
| `any`, `map`, untyped `list`, a function, or a type holding one. This includes a handler with no declared result | `KS_EXPOSE` |
| The block library's own `handle` type, such as `web.Response` | Returned |

- `exposed`, `exposed: true` or `exposed: false` must be written. A variable or expression is refused.
- To return part of a model, declare a struct with the public fields and return the model as it. Only those fields are kept.
- ⚠️ The check reads the declared type of the handler's result. Text the program builds itself (`user->toJson()`), view markup, thrown payloads a library's `fail` hook writes out and function values handed to a library are not checked.
- ⚠️ `map` and `any` fields inside the library's own `handle` type are trusted. A typed `handleX` type with such a field is refused.
- An exposed model composes only exposed ones. `orm Admin(exposed) with [Secret]` is `KS_EXPOSE` where it is declared, also when `Secret` comes through another record.
- ⚠️ Fields written out are the author's choice. A `Secret` value assigned or returned as an exposed model or struct that declares the same fields, such as `{id: int, hash: string}`, passes, and those fields are sent. So does a derived field, `hash from Secret`. Declare only the public ones.
- A field is left out by checking the value against a copy of the type without it, on the VM and in standalone programs. A field the compiler cannot see through still refuses the whole result, and so does a tagged enum whose payload would lose a field.

Check: `cargo test --locked --all-features --test it model_exposure::`.

## Model IDs and relations

The library supplies both types. The compiler gives each model its own ID type, describes each relation and never adds a query.

```kscript service
import "kscript/orm" as orm

orm User(table: "users") { id: orm.Id, name: string, posts: orm.HasMany<Post>(by: .author), profile: orm.HasOne<Profile> }
orm Post(table: "posts") { id: orm.Id, author: User.Id, editor: User.Id?, title: string, tags: orm.ManyToMany<Tag> }
orm Tag(table: "tags") { id: orm.Id, name: string, posts: orm.ManyToMany<Post> }
orm Profile(table: "profiles") { id: orm.Id, user: User.Id(unique), bio: string }

let user = User->with([.posts])->find(1)   // the user with its posts, or null
```

| Rule | Detail |
| --- | --- |
| ID type | A field typed as the library's exported `Id` declares `User.Id`, with the library's rules. The first such field counts. An importer writes `models.User.Id` |
| Mixing IDs | A `Post.Id` where a `User.Id` is expected is `KS_TYPE`, also for a `list<Post.Id>` and a written list. A plain `int` is checked against the rules, so `find(7)` and route text still work |
| ⚠️ Not caught | IDs are plain scalars when run. A value whose static type is lost carries no model: `a ?? b`, a ternary, `if` as a value, `list->push(id)`, `list[0]`, `any`, a map kept in an untyped binding, a record literal inside a list literal, a literal given to a union of structs, and a whole record passed as another record with the same fields. A library parameter declared `map` is untyped too: `create(values)` and `update(id, changes)` of `kscript/orm` take another model's ID |
| The other side | `author: orm.BelongsTo<Author>` is the one record that a field of this model points to. The library receives `by` (this model's field), `toKey` and `model`. It needs one field typed `Author.Id`, or `(by: .author_id)` |
| Relation | A field of a one-parameter generic record the library exports, such as `HasMany<Post>`, when its `FieldType` declares `relation?`. The library receives `{kind, by, model}` |
| Linking field | `by` is the one field of the other model typed as this model's ID. With several, the relation names one: `(by: .author)`. None, an unnamed choice, a field of another type, or a model without its own ID is `KS_RELATION`. In a model related to itself, its own ID does not count: `parent: Cat.Id?, kittens: orm.HasMany<Cat>` |
| Default table | When the library's `block` takes `table: string? = null`, a model without `table:` is named in snake case and plural: `BlogPost` is `blog_posts`, `HTTPLog` is `http_logs`. `kscript/orm` does this. See the endings below |
| Shared table | Two models on one table are `KS_DUPLICATE`, unless both write `table:`. This covers other files, libraries, models declared inside functions and blocks, casing (`HTTPLog`, `HttpLog`) and a default equal to a written `table:`. No model may share a hidden link table, with or without `table:`, because it would read and write the pairs. Write `(through: PostTag)` to use your own model |
| Written table | With such a library, `table:` is text or a constant. Anything computed, `null` included, is `KS_CONST`. A direct `orm.block(..)` call is not a model declaration and is not checked |
| Many to many | The record named `ManyToMany`. Both models need an `Id`. The library receives `by` and `to`, the link table's columns for this model's ID and the other's: each model's name in lower case with underscores, `BlogPost` as `blog_post`. It creates the table |
| `(through: PostTag)` | Your own link model instead. It needs one field of each model's ID type. The library receives those as `by` and `to`, and the model as `through`. When both models are the same, `by:` names the field with this model's ID: `(through: Follow, by: .follower)` |
| Link model required | A model linked to itself, or any two relations in the program whose hidden tables would share a name: two to one model, models of one name in two files, or `Blog` with `PostTag` beside `BlogPost` with `Tag`. Also when only the other side has a link model (`KS_RELATION`) |
| Primary key | The library also receives `key` and `toKey`, the fields the IDs come from, so it can refuse a model whose primary key is another field |
| Relation from `with [..]` | One with options is `KS_RELATION`. Write it in the model |
| Two models naming each other | Allowed. The described `model` lists its own relations with `model: null`, so `list<Self.Field>` loads one level. [`list<Self.Path>`](language.md#paths-of-relations) loads as many as the caller names |
| Other file | The other model's file must be imported directly, else `KS_RELATION` |
| `list<Self.Field>` | A verb such as `with` takes `[.posts, profile]`, written in place. An unknown field is `KS_ENUM`, a variable is `KS_ARGUMENT` |
| Exposure | A relation to an unexposed model is [left out of a response](#exposed-models) |
| JSON | `kscript/orm` leaves a relation out until `with` loads it. A loaded one is written under the field name: `"posts": [...]` (`[]` when empty), `"profile": {...}` or `null`. It uses `jsonAs`. ⚠️ That JSON does not check back into the model |

A library that orders, groups or searches by a `Self.Field` must refuse a hidden one itself: the compiler does not know what the library does with the field.

Default table endings apply to the whole name. There are no irregular plurals, so write `table:` for those (`Person` would be `persons`). Name a model in the singular.

| Name ends in | Table adds | Example |
| --- | --- | --- |
| A consonant and `y` | `ies` for the `y` | `Category` is `categories`. `Day` is `days` |
| `s`, `x`, `z`, `ch`, `sh` | `es` | `Status` is `statuses`, `Box` is `boxes`, `Branch` is `branches` |
| Anything else | `s` | `Book` is `books` |

### The ID of one of several models

```kscript service
import "kscript/orm" as orm

orm Comment { id: orm.Id, target: Post.Id | Video.Id, text: string }
orm Post { id: orm.Id, comments: orm.HasMany<Comment> }
orm Video { id: orm.Id }

fn title(target: Comment.target): string => match target {
    Post.Id => "post {target.id}"
    Video.Id => "video {target.id}"
}
let note: Comment = {id: 1, target: {type: "post", id: 3}, text: "Hi"}
echo title(note.target)
```

| Rule | Detail |
| --- | --- |
| Value | `{type: "post", id: 3}`. `type` is the model's name in lower case with underscores, `BlogPost` as `blog_post` |
| Type name | `Comment.target`, for a parameter or result. The form with the vertical bar is written only in a model's field |
| Reading | `match` first. Arms are the IDs as the file writes them, `Post.Id` or `models.Post.Id`, and every one is named or the match ends with `any`. Inside an arm `target.id` is that model's ID |
| Mixing IDs | In a literal, `{type: "post", id: video.id}` is `KS_TYPE`, and so is a `type` the field cannot hold. In a literal `type` is text or a constant, else `KS_CONST`. A `catch` after the literal changes none of this. For a `type` known only when run, check untyped data as `Comment.target`. A bare ID is refused, because it does not say its model. ⚠️ The [cases above](#model-ids-and-relations) that lose an ID's model lose it here too |
| Parts | 2 to 32 IDs of models of one library. No `?`, default or `list`. Two models of one name, or of one `type` such as `HTTPLog` and `HttpLog`, are `KS_DUPLICATE` |
| The other side | `orm.HasMany<Comment>` on `Post` matches the field and its `type`. It counts as a linking field, so a second one needs `by:`. A link model cannot use such a field |
| Library | `FieldType` declares `targets?: list<string>` and `Relation` declares `target?: string`, else the field is `KS_RELATION`. `name` is the type of the IDs |

⚠️ Not built: loading the target itself through `with`. Match, then `find`.

Check: `cargo test --locked --all-features --test it -- model_relations:: default_tables:: polymorphic_ids::`.

## Component actions

**Experiment, `host` builds.** A component keeps its own values between clicks. A page can call only what it declares as `action`. Everything else is private to the program.

````text
import "kscript/component" as component
import "kscript/view" as view

component Cart {
    owner: string
    gone: list<int> = []

    action remove(id: int) => {gone: gone->push(id)}
    fn reset() => {gone: []}   // no page can call this

    ```html
    <k:for item in left(owner, gone)><button on:click={remove(item.id)}>Remove {item.name}</button></k:for>
    ```
}

fn home() => ```html
    <h1>Cart</h1>{Cart(owner: "ann")}
```
````

An action has the same body as a component `fn`: it sees each field as a local and returns the fields it changes. Returning nothing changes nothing.

| Generated | Meaning |
|---|---|
| `Cart(owner: "ann")` | The live component as `view.Html`. It takes each field by name, and a default may be left out. Only this one keeps its values and can be pressed |
| `Cart.Action` | A closed enum of the declared actions. A `fn` is never in it. Not generated without an action |
| `Cart.apply(this, action, input: map): Cart` | Runs the named action and returns the next state. It stores nothing |
| `Cart.view(this)` | The markup of one state, for a test or a mail. It is a [typed view](#typed-views), with no `<k:layout>` |
| `Cart.dispatch(this, action, input)` | `view` of what `apply` returns |

A state value is a literal with its type: `let now: Cart = {owner: "ann"}`.

### Calls

| Write | Detail |
|---|---|
| `on:click={remove(item.id)}`, `on={remove(item.id)}` | A button that runs the action with these values. They are checked like any call (`KS_TYPE`, `KS_ARGUMENT`). Without parameters, leave the brackets out |
| `<form on:submit={save}>` | A real POST form. Each parameter needs one `bind={parameter}` or an `<input name="parameter">` in it (`KS_ARGUMENT`), and `on:submit={move(item.id)}` gives the first ones itself |
| `on:click={draw}` | Draws again. An action that you name `draw` runs instead |
| `on:EVENT.word={action}` | Any element. The library names its events, their words and the inputs that each fills. An unknown event or word is `KS_VIEW` with those that exist. `click` is for a `<button>` only |
| `on:input.1s={save}`, `on:change={save}` on a form | Only with the action of its `on:submit`, which it sends by itself |
| `on:done.NAME.ACTION={call}`, with `.page` | After that action of a component. What the call leaves open must be an input of it that is always there (`KS_ARGUMENT`), of the same type (`KS_TYPE`) and not hidden (`KS_HIDDEN`) |
| `drag.kind={value}`, `on:sort.kind`, `on:drop.kind` | Without a kind, it is the name of the component in lower case |
| `{Part(args, later: "text")}` | Draws the text, and the part once it is due. A field cannot be named `later` (`KS_DUPLICATE`) |
| `disabled={expression}` | The press is not offered while it is true, and the server refuses it |
| Where a form posts | ⚠️ No component's `html` fence can hold `formaction`, `formmethod` or `<base>` (`KS_VIEW`). Markup inserted from another view is not checked for them |
| The library | `on:` and `bind` need a component library that draws live pages, `KS_VIEW` otherwise |

### Bound inputs

| Rule | Detail |
|---|---|
| `bind={title}` in an `on:submit` form | The parameter `title` of that action. A name that the action does not declare is `KS_NAME` |
| `bind={query}` anywhere else | The field `query` |
| Words after `bind` | `bind.live`, `bind.live.500ms`, `bind.change`, `bind.blur`, and `bind.address` for a field. Another word is `KS_VIEW` |
| It writes | `name`, and the value or the choice that is set. Do not write `name`, `value` of a text input, `checked` or `selected` beside it |
| The control must send the type | One tick box is a `bool`, tick boxes with a `value` or `select multiple` are a list, `type="file"` is an `Upload`. A wrong one is `KS_TYPE` and names the right one |
| `{error(title)}` | What is wrong with that input. A name without an input is `KS_NAME` |
| Reading | An input is read [as a form field](language.md#read-a-form) of its type. A blank `int?` is `null`. A `bool` or list that is not sent is `false` or `[]`, and anything else is `KS_FIELD` |
| Failed inputs | The `Validation` has `errors`, a list of `{code, path, expected}`. A failing item is named, such as `ids[1]`. No submitted value is included |

### Computed values

| Rule | Detail |
|---|---|
| `computed name(): Type` | Read as `{name()}` in the markup and in other computed values. It is not a field, an input or an action. An action, a `fn` and code outside the component cannot call it. It takes no parameters, guard or add-on, and its type is required (`KS_SIGNATURE`). Needs a [typed view](#typed-views) |
| Pure | A computed value reads only the fields. Output, any host call such as the clock or a file, a call through a function value, an [add-on that keeps results](language.md#keep-a-result), and a value that reaches itself are `KS_COMPUTED`. Everything it calls is checked too |

`computed` is a word only before a name and `(` inside a named block.

### What a press may do

The component library carries out a press. The compiler gives it one function for each component, which checks the press against the page that was just drawn.

| Rule | Detail |
|---|---|
| Offered | The action and its values must equal one that the markup wrote for this visitor. A button inside a `k:if` that is not taken was not written |
| Fields | Only a field that an action returns or a control binds is kept. The page passes the others in again |
| Never kept | A `hidden`, `private` or `private set` field, and a model that is not exposed, at any depth. An action that returns one does not build (`KS_HIDDEN`, `KS_PRIVATE`, `KS_EXPOSE`) |
| Passed in | The library gets each field, or property such as `row.id`, that an action reads. A press is refused when the page now passes another value. A field that only the markup reads may change |
| Another package | May declare components. It may not call the library's page functions itself (`KS_GRANT`) |
| A state that no longer fits its types | Starts again from what the page passes |

What the library signs and refuses is in [security](security.md#live-components).

### Looks for windows and terminals

**Experiment, `host` builds.** `html` is how a component looks on a page. `look NAME` is how it looks for the library imported as `NAME`. The state and the actions are the same.

````text
import "kscript/component" as component
import "kscript/view" as view
import "kscript/desktop" as ui
import "kscript/terminal" as terminal

component RecipeCard {
    title: string
    likes: int = 0
    action like() => {likes: likes + 1}

    ```html
    <h3>{title}</h3><button on={like}>Like ({likes})</button>
    ```

    look ui => ui.column([
        ui.text(title, variant: "title"),
        ui.button("Like ({likes})", like),
    ])

    look terminal => terminal.text("{title}: {likes} likes")
}

let card: RecipeCard = {title: "Pancakes", likes: 0}
ui.window("Recipe", card, RecipeCard.ui)
terminal.print(RecipeCard.terminal(card))
````

| Rule | Detail |
|---|---|
| Generated | `RecipeCard.ui(this: RecipeCard)`, with the result type of the library's `look`. It can be called or passed as a value |
| Body | `=>` and one expression, or a block with `return`. Not checked by the view library, so no `html` fence is needed beside it |
| What it reads | Each field as a local, each `computed` as `name()`, and each `action` and `fn` as a function. Call one with a type parameter as `RecipeCard.name(this, …)` |
| Actions | `like()` returns the whole next state and changes nothing. Its parameters are the inputs without a default. A `->can` guard still runs on every call |
| The library | Opts in with `export fn look(value: T): R`. `T` and `R` are `string` or a type the library exports. It is given what the body returns and may check or clean it |
| Another file | An exported component exports its looks: `cards.RecipeCard.ui(card)` |

| Mistake | Result |
|---|---|
| `look window` with no import called `window` | `KS_IMPORT` |
| An import that exports no such `look` | `KS_SIGNATURE` |
| Two looks for one import, or a member with its name | `KS_DUPLICATE` at the look |
| A field, `computed` or handler named `this`, or as any other import of the file, in a component with a look | `KS_DUPLICATE` at the member |
| A body that returns something else than `T` | `KS_TYPE` |

`look` is a word only before a name and `=>` or `{` inside a named block. ⚠️ `ui` inside the look is the import, so no field can be called `ui` in that component. The component's own names (`apply`, `view`, `dispatch`, `Action`, `Patch`, `Field`) cannot name a look.

Check: `cargo test --locked --all-features --test it component_looks::`.

### Components in other files

`export component` shares one between files:

```text
import "./cards.kscript" as cards            // or: import "./cards.kscript" { IssueCard }

let state: cards.IssueCard = {issue: issue}
let next = cards.IssueCard.apply(state, cards.IssueCard.Action.close, {})
let html = cards.IssueCard.view(next)
```

| Another file can use | It cannot use |
|---|---|
| The live component `cards.IssueCard(issue: issue)`, the state type and its `Field` enum | A `fn` or `computed` of the component (`KS_PRIVATE`, or `KS_FIELD` for a computed value) |
| `Action`, `apply`, `view`, `dispatch` and its [looks](#looks-for-windows-and-terminals) | `cards.IssueCard` as a value |
| An action called directly, with its `->can` guard | Anything of a component that is not exported |

The markup, guards and imports are those of the file that declares the component. ⚠️ A field or input type that the file does not export stays unnameable elsewhere, as with an exported struct.

| Mistake | Result |
|---|---|
| `on={reopen}` naming a `fn` | `KS_VIEW` at the reference. Write `action` where the method is declared |
| `on={nope}`, or `on=` on anything but a `button` in a typed view | `KS_NAME`, `KS_VIEW`. The same for `on:submit=` on anything but a `form` |
| `apply` with an unknown action | `KS_ENUM`. Bind posted text with `let action: IssueCard.Action = text catch Type => …` |
| An input that is missing, mistyped or not declared by the action | A catchable `Validation`. The action never runs |
| A returned field that breaks its refinement or type | A catchable `Validation`, unless the action writes its own result type |
| `->can(policy)` on an action where the policy takes a parameter | `KS_SIGNATURE`: it would check what the client sent. The guard also holds for `apply`, `dispatch` and a direct call |
| `action`, `computed` or `look` in any other block | `KS_SIGNATURE`, or `KS_VIEW` in a `view` |
| An action called `apply`, or a member called `view` or `dispatch` beside a view library | `KS_DUPLICATE` |

`kscript/component` and `kscript/routes` answer the presses ([guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-component/README.md)).

`action` is a word only before a name and `(` inside a named block, so fields and variables may use it. A typed view asks its library for the button's attributes through `control(name: string): string`. A handler can return the view itself: `Html`, or a `declare` result when the block exports `handleHtml(self, value: string)`. A `declare` result without that hook is `KS_TYPE`, so it never falls through to `handleJson`.

⚠️ Input is checked before an action's `->can`, so a refused caller with bad input gets `Validation`, not `Forbidden`. ⚠️ A policy on a `fn` that an action calls does see what the action passes it, so never pass client input to a permission check. ⚠️ An action that returns a `map` it was sent lets the client set any field. ⚠️ Code that calls `apply` with a request of its own checks the session, origin and permission itself. ⚠️ Arithmetic overflow stays a fatal limit. ⚠️ A sealed field type such as `view.Html` is refused.

Evidence: [`tests/live_components.rs`](../tests/live_components.rs), [`tests/component_actions.rs`](../tests/component_actions.rs), [`tests/component_dispatch.rs`](../tests/component_dispatch.rs), [`tests/view_handler.rs`](../tests/view_handler.rs).

## View declarations

**Experiment.** `view BookPage(book: Book) { ```html … ``` }` declares a function. It needs a view library imported as `view`: one that exports `sealed type Html with [string]`. The function returns `view.Html` ([typed views](#typed-views)). `export view` exports it.

| Aspect | Detail |
|---|---|
| Lowering | `fn BookPage(book: Book): view.Html { … }`: the literal markup joined with each slot, escaped for its place |
| Checks | [`views::check`](../src/views.rs) with the parameters as slots and no handlers. A slot nobody declared is `KS_NAME`, a slot in an event, `srcdoc` or other URL sink or any handler is `KS_VIEW` |
| Field paths | `{book.title}` is an expression with its place in the markup, so an unknown field is `KS_FIELD` there |
| URL slots | A slot is allowed only in `a href`, `img src` and `form action`, and only when the value opens with the slot or with a literal `/` (not `//` or `/\`), `#` or `?`. For a slot that opens it the library allows only `http`, `https`, `mailto` and `tel` (`href`) or `http` and `https` (`src`, `action`) schemes or a relative URL. It percent-encodes every other one |
| Markup shapes | A slot straight after `<` or `</` is `KS_VIEW`, as is `<![CDATA[`. Foreign content (`svg`, `math`) is tracked by depth, so a nested end tag never reopens HTML. A slot that opens a URL followed by a literal `:` before `/`, `?` or `#` is `KS_VIEW` (no scheme built across slots). `data-*` names that libraries read as code (`data-hx-*`, `data-bind`, `data-ng-*`, …) are not slot attributes. The library also refuses an empty value inside a path, and an empty or `/` value that opens a URL before a literal `/` or `\` |
| Raw text | `script`, `style`, `xmp`, `iframe`, `noembed`, `noframes` and `noscript` bodies stay verbatim. A declared name or method in `{…}` there is `KS_VIEW`, so a slot never looks filled when it is not. Other braces are code |
| Refused markup | A slot written where it could extend `</textarea` or `</title`, a quote in an end tag, `<plaintext>`, a `<template>` in `<select>`, a `<noscript>` body with an unfinished tag, comment or raw text element, a `<` inside a raw text or `title`/`textarea` element in `<svg>`, `<math>` or `<select>`, a slot inside `<svg>` or `<math>` (the parser's rules differ there), `foreignObject`, `mi`, `mo`, `mn`, `ms`, `mtext`, `annotation-xml` or markup in `desc` there, an unclosed tag, comment or raw text element and a `<!--` inside `<script>` are `KS_VIEW` |
| Errors | Name not capitalised, a parameter that is not `name: Type`, a second fence or any other child is `KS_VIEW`. A duplicate parameter is `KS_DUPLICATE` |
| Parameters | Types as for functions, `T?` and `= default` included. No named choices |
| Editor | In an html fence, hover, definition, references and rename treat `{book.title}` as the expression it stands for (parameter, then field types), and `on={action}` reaches its `fn`. Completion offers the parameters or fields after `{`, the fields of the slot's type after `.`, and the methods after `on={`. A component's fields and methods use the same rules, also in its methods and as `Card.add` or `Card.Action.add`. ⚠️ A component's fields, methods and inputs do not rename: state keys and posted names are data the editor cannot find. A computed value, the component and the types it names do. Covered by [`tests/lsp.rs`](../tests/lsp.rs) |
| Evidence | [`tests/view_html.rs`](../tests/view_html.rs): both backends, and the compile errors with spans |

### Markup without a fence

A view's block may hold the markup itself. It is the same text as the fence: the same checks, escaping and `k:` tags, and errors at the same places.

```kscript fragment
export view Card(title: string) {
    <article><h1>{title}</h1></article>
}
```

The block is markup when it starts with `<` or `{name`. Its closing `}` ends the last line (`view Site { <hr> }` on one line also works). Where a brace could be read two ways the compiler refuses it:

| Written in the block | Result |
| --- | --- |
| A literal `}` in view text | Write `&#125;`, or use the fence |
| A literal `{` that opens no slot | Write `&#123;` or `\{` |
| `{` or `}` inside a tag, other than `attribute={value}` or a slot in a quoted value | `KS_VIEW` |
| `{` or `}` inside `<style>`, `<script>`, `xmp`, `iframe`, `noembed` or `noframes` | `KS_VIEW`. Use the fence |
| A `}` in text, comments aside, that does not end a line, or has `<` after it | `KS_VIEW` |

Comments (`<!-- -->`), `k:` tag headers and `<k:raw>` bodies keep their braces. The formatter leaves the markup, indentation included, as written.

### A function that returns a fence

A function whose whole body returns one `html`, `css` or `javascript` fence needs no result type, and `kscript check` warns (`KS_RETURN_TYPE`) when one is written. `css` and `javascript` fences are `string`s. In a file that imports a typed view library as `view`, an html fence is a [typed view](#typed-views) returning `view.Html`:

````kscript
fn greeting(name: string) => ```html
<p>Hello {name}</p>
```
````

| Case | Result |
| --- | --- |
| No result type, or `view.Html`, with a typed `view` import | A typed view: the same checks, escaping and `k:` tags |
| Another result type, such as `string` | The fence's text, unchanged, for templates a library fills in |
| No typed `view` import | The fence's text, a `string` |
| `let` lines before the `return`, and the result type `view.Html` | A typed view with [locals](#locals-of-a-view). The type is needed here |
| A function inside another one, or a function value such as `fn(row) => …` | The same rules. Its slots may also use the names around it |
| Other statements before the `return`, or a generic function | An ordinary function: the fence is text |

## Typed views

**Experiment.** A `view` compiles to code that returns `view.Html`. No template runs at run time.

````kscript fragment
export view Card(book: Book, note: string?, done: bool = false, content: view.Html? = null) {
    ```html
    <li title={note}><input checked={done}><a href="/b/{book.id}">{book.title->upper()}</a>{content}</li>
    ```
}
export view Shelf(books: list<Book>) {
    ```html
    <k:layout Site(title: "Books") />
    <k:if (books.length == 0)><p>None</p><k:else /><k:for book in books>{Card(book, null)}</k:for></k:if>
    ```
}
````

| Written | Meaning |
| --- | --- |
| `{expr}` | Any expression that starts with a name, calls included. `{ x`, `{1}` and `\{` are literal |
| `<k:if c>` `<k:else if c />` `<k:else />` `</k:if>` | Branches |
| `<k:for x in xs>`, `<k:for i in 0..n>`, `<k:for key, value in map>` `</k:for>` | The meaning of KScript `for`. A list has no index form |
| `<k:match e>` `<k:case p />` … `<k:else />` `</k:match>` | The first case equal to `e` |
| `<k:let n = e />` | A local of the enclosing block |
| `<k:layout V(args) />` | First in the fence. The rest becomes `content:` of `V`, which declares `content: view.Html`. At most 8 deep |
| `<k:page value>` `</k:page>` | Around the whole view: [the document](#the-document-of-a-page) |
| `<k:raw>` `</k:raw>` | The body is copied as written: braces are literal and no slot or tag is read. It must be complete HTML |
| `name: T?`, `name: T = value` | Nullable parameters and defaults |

`k:` tags are written in lower case and sit in element text (a comment may mention them). A tag's header is KScript: the first `>` outside brackets and strings ends it, so `->`, `=>` and `>=` do not. So that `a > b` can never end a tag early, an opening tag takes no space before its `>`, the text after it holds no bare `>` up to the next tag (write `&gt;`), and a comparison goes in brackets: `<k:if (a > b)>`. A comparison written with no space, such as `a>b`, reads as the tag `a` followed by the text `b`; the closing `>` you meant then makes it an error. The retired `{if}`, `{for}`, `{end}` and other brace directives are `KS_VIEW` errors that name the new form. Editors read braces and tag headers as KScript: completion, highlighting and errors work inside them, and each `<k:if>`, `<k:for>`, `<k:match>` and `<k:page>` pairs with its closing tag.

### Locals of a view

A typed view may start with `let` lines, before its fence. They are ordinary locals: any expression, an optional type, and the usual scope and errors.

````kscript fragment
view Page(post: Post, content: view.Html) {
    let title = post->fullTitle()
    ```html
    <title>{title}</title><h1>{title}</h1>{content}
    ```
}
````

| Rule | Detail |
| --- | --- |
| What may come before the fence | Only `let`, all of it before the fence. `var`, `echo`, a loop or a second fence is an error |
| Where | A `view`, and a function that declares `: view.Html`. The markup must be a fence: unfenced markup takes no `let` lines |
| Not in | A component (use `computed`) or a view kept as source: `KS_VIEW` |
| Inside `<k:for>` or `<k:if>` | `<k:let n = e />` |
| A value that belongs to a type | A struct method, as in `{post->fullTitle()}` |

### The document of a page

`<k:page value>` writes the doctype, `<html>`, `<head>` and `<body>` from one typed value of the view library. A page uses `<k:layout Site(…) />`, and `Site` uses `<k:page>`.

````kscript fragment
view Site(title: string, theme: string?, content: view.Html) {
    let full = "{title} · Books"
    ```html
    <k:page view.Page(title: full, lang: "en", url: "https://e.org/", styles: ["/assets/app.css"])>
      <head><link rel="stylesheet" href="https://e.org/badge.css"></head>
      <body class={theme}><main>{content}</main></body>
    </k:page>
    ```
}
````

| Part | Rule |
| --- | --- |
| The value | Any expression of the library's own `Page` type: `view.Page(…)`, `<k:page p>` or a call. A `map`, `any` or nullable value is `KS_TYPE`, and an unknown field is `KS_LABEL`. It is read before the page, so it sees `let` lines but no `<k:let>` of the page |
| Position | Once, around everything. Not with `<k:layout>` in the same view, and not in a component |
| `<head>` | Optional, first, without attributes. It holds only `link`, `meta`, `script`, `style`, `noscript` and `template`, with the usual slots in their attributes, and `k:` tags. Text is `KS_VIEW`, a `{html}` slot and text in `<k:raw>` included: a browser would start the body there. A `<k:let>` in it stays in it |
| `<body …>` | Optional, around everything after the head. Write it for its attributes, which keep their usual slots. Without it a plain `<body>` is written |
| Written by hand in the page | `KS_VIEW` for a doctype, `html`, `title`, `base`, a charset, `viewport`, `description`, canonical or `hreflang` link, `og:type`, `og:title`, `og:description`, `og:url`, `og:image`, `og:locale`, `og:locale:alternate` or `twitter:card`, in `<k:raw>` too. So that none hides, `rel`, `name`, `property` and `http-equiv` of a `link` or `meta` hold no `&`. An svg keeps its own `title`. Tags inside an `{html}` value are not seen |

The compiler writes no tag itself: it calls `view.page(value, head, body)`. The [`kscript/view` guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-view/README.md#the-document-of-a-page) lists the fields and what each writes.

| Slot | Value |
| --- | --- |
| Element text | `Html` unchanged (`Html?` shows nothing when null). Anything else is escaped |
| `title`, `textarea`, a quoted allowlisted attribute | Escaped. `Html` is `KS_TYPE` |
| `href`, `src`, `action` | As above: the value that opens the URL is checked, later parts are percent-encoded |
| `<link rel="canonical" href="{url}">`, also `alternate`, `next`, `prev`, `author`, `license`, `help` and icons | A checked URL, `http`, `https` or relative. The literal `rel` comes first |
| `<script src="/js/{name}.js">`, and `link` with `rel="stylesheet"`, `modulepreload`, `preload`, `manifest` or `prefetch` | The address starts with a literal `/`. Each slot is one plain file name: letters, digits, `-`, `_` and `.` |
| `<meta name="description" content="{text}">` | Escaped. The literal `name` or `property` comes first and is one that only describes the page: `description`, `keywords`, `author`, `robots`, `theme-color`, `color-scheme`, `csrf-token` and similar, or `og:…`, `twitter:…`, `article:…` and the other social ones. One that holds an address, such as `og:url`, `twitter:image` or `article:author`, takes a checked URL. `http-equiv`, `referrer`, `viewport` and unknown names take no slot |
| `hreflang` | Escaped |
| `disabled={done}` and other boolean attributes, unquoted | A `bool`. The attribute is left out when false |
| `title={note}` and other allowlisted attributes, unquoted | Quoted and escaped, left out when null |
| `style="--c:{color};--pad:{n}px"` | Each slot is one value of a property you wrote: an `int`, a `float` or a `string` that holds one colour (`#8A50FF`), word, number or gradient. Anything else fails when the view runs. Beside a slot, only `calc`, `clamp`, `max`, `min`, `var`, `rgb`, `rgba`, `hsl`, `hsla`, `rotate`, `scale`, `translate`, `translateX`, `translateY` and the CSS gradients may be called, with no quote, comment, escape or `url(` |
| `viewBox="0 0 {w} {h}"`, `width`, `cx`, `transform="rotate({a})"`, `dur="{n}s"` and other svg numbers | An `int` or a `float`, else `KS_TYPE` |
| `fill="{color}"`, `stroke`, `stop-color`, `flood-color`, `lighting-color`, `color` | One colour or word, as in `style` |
| `fill="url(#ring-{id})"`, also in `clip-path`, `mask`, `filter`, `marker-*` | An id on the same page, percent-encoded |
| `d`, `path`, `points` inside `<svg>` | Escaped |
| `<script type="application/json">{data}</script>`, or `application/ld+json` | The value as JSON, with `<`, `>` and `&` written as JSON escapes. The slot is the whole body. `{data}` and `{data->toJson()}` are the same. Hidden and private fields stay out, and an [unexposed model](#exposed-models) or `any` is refused, as is `toJson` with an argument (`KS_VIEW`): build a struct to choose fields. A `string` is written as a JSON string, whatever it holds |

Inside `<svg>`, text, `href`, `to`, `from`, `by`, `values`, `attributeName` and event attributes take no slot, and `<math>` takes none at all. These rows are for typed views only. A whole `style={x}` is refused: choose between two values with `{small ? 24 : 48}`, or between two elements with `<k:if>`.

The library contract, besides the sealed type:

| Export | Use |
| --- | --- |
| `escapeValue(value: any): string` | Text, `title`, `textarea`, attributes |
| `escapeUrl(value: any, attribute: string, next: string): string` | The value that opens a URL. `next` is the literal character after it. Refuses unsafe schemes, `//host`, and an empty or `/` value before a slash |
| `escapePath(value: any): string` | Later URL parts and `url(#…)` ids, percent-encoded, never empty |
| `escapeCss(value: any): string` | Text in `style` and colour attributes: `#` and letters or digits, or letters, digits, `-`, `.` and `%`. It throws for anything else. Without it such a slot is `KS_SIGNATURE`. Numbers do not need it. `kscript/view` also accepts gradients of those |
| `escapeAsset(value: any): string` | One file name in a `script src` or stylesheet address. It throws for a folder, `..` or `%`. Without it such a slot is `KS_SIGNATURE` |
| `page(self: Page, head: Html, body: Html): Html` | The document of a `<k:page>`. `Page` is the library's own type. `head` is the markup inside the author's `<head>`, and `body` the whole `<body>`. Without it, or with another signature, `<k:page>` is `KS_SIGNATURE` |

Errors are `KS_VIEW` unless a row says otherwise. Every tag, comment, block, `svg` and raw text element must be closed. Limits: 32 nested blocks, 1 KiB per expression, 4096 slots and directives, 1 MiB of source and of output. A routes or `handleHtml` handler may return `view.Html`. Views and sealed types are part of the language in every build. Component blocks still need a `host` build: they lower separately. [`tests/view_html.rs`](../tests/view_html.rs) covers both backends.

## Named builders

In a [named environment](packages.md#named-run-environments), the imported alias precedes the name, for example `environment local(default)`. The library exports `block(name: string, parent: map)` returning a public interface. The private `build` function takes that interface and returns the updated setup. The compiler can infer its return type from the contract. Inside the builder, `Setup` and exported constants such as `Mailpit` come from the imported library. A child receives its parent's finished setup. Only the selected target supplies the final command result.

A top-level named block can list its steps instead of declaring `build`. Each step is a call to a library export whose first parameter is the block interface, applied in order. `environment local(default) { run(as: site) provide([mailpit]) }` compiles to the same builder as `fn build(setup: Setup) => setup->run(as: site)->provide([mailpit])`. This applies only when the imported library has the builder `block(name: string, parent: map)`. The header accepts `default` and `extends: name` once each. A step cannot take a body, children or `->` modifiers. Write `fn build` for local bindings and use a top-level function for shared values. The [command tests](../tests/commands.rs) compare the lists, plans and locks of both forms. This is the F1 experiment of elegant blocks.

## Doc comments and attributes

`///` lines above a declaration are Markdown documentation. A closed set of attributes can follow them. There are no user-defined attributes and no macros. This is F19, decided by the user on 17 December. `@cases` and `@only` for tests were added on 25 December.

```kscript
/// Adds one to a number.
/// - x: the number to increase
@example {
    assert(lib.inc(1) == 2)
}
export fn inc(x: int): int => x + 1

@deprecated(use: inc)
export fn plusOne(x: int): int => x + 1
```

| Attribute | Meaning | Check |
| --- | --- | --- |
| `@example { … }`, `@example("title") { … }` | Code written as a consumer would, with the declaring file imported under its package name. It may `import` and `assert` | `kscript test` runs each one. In a library, an example resolves imports as the library's source does: its own package, the libraries it declares and what those declare, from the nearest enclosing project that lists them. Other libraries in that project stay denied. An example has no host access and needs no lock |
| `@deprecated`, `@deprecated(use: name)` | Use sites warn `KS_DEPRECATED` and carry `use` for the quick fix. `check --fix` writes it only for a call, `old(…)` in the same file or `alias.old(…)`, of a function whose whole body passes its parameters on to the new one, where both take and give the same, neither has a guard or an add-on, and the new one does not come back to the old. Everything else stays a suggestion | `use:` must resolve, else `KS_DOC_LINK` |
| `@see(name, …)` | Cross-links | Each name must resolve, else `KS_DOC_LINK` |
| `@category("Routing")` | Docs grouping | One string |
| `@experimental` | Use sites report `KS_EXPERIMENTAL` as information | No arguments |
| `@internal` | Exported but left out of docs and completion | Exports only |
| `@throws(Kind, …)` | Documented failures of a function | A direct `throw` of an unlisted type is `KS_THROWS` (warning). Callees are not traced |
| `@cases(rows)` | [One test for each row](testing.md#set-up-make-a-table-skip) that `rows()` gives | Functions only, one name |
| `@only` | Run [only the marked tests](testing.md#set-up-make-a-table-skip) | Functions only, no arguments |

| Rule | Detail |
| --- | --- |
| Where | Functions, `const`, `type`, `interface`, `enum`, exported named blocks, and the fields of an interface or members of an enum (`///` plus `@deprecated`, `@see`, `@experimental`, `@internal`). Block fields in `model` and similar blocks take `///` only |
| Parameters | `- name: text` lines in a function's doc. A name that is not a parameter is `KS_DOC` |
| Errors | An unknown attribute, or attributes with no declaration after them, is `KS_ATTRIBUTE` from the parser. A wrong target, bad arguments, a duplicate (only `@example` and `@see` repeat) or `@internal` without `export` is `KS_DOC` |
| Not written | There is no `@since`. The docs command computes it from release history. Grants, signatures and results also come from the compiler |
| Production | The parser checks the syntax and drops the data. Nothing reaches the image or VM. `kscript check` tells the mistakes in every build. Warnings, `describe`, hover and `kscript test` examples need a developer build |
| Older libraries | A plain `//` run above an export still documents it when no `///` is present |

`kscript describe FILE` adds a `docs` list: per symbol `docs`, `examples[{title, code}]`, and when present `deprecated{use}`, `see`, `category`, `experimental`, `internal`, `throws`, `parameters[{name, docs}]` and `members`. Hover shows the deprecation, the text and the first example. Signature help shows parameter docs, completion marks deprecated names, and a quick fix replaces a flagged local use with the `use:` name.

## Named children and a program index

A library can name its children and let the compiler collect the names across the whole program. It exports `enum RouteName { unnamed }`, `modifyName(self: S, name: RouteName): S`, `index(): map => {}` and a function whose first parameter is `RouteName` and whose last is `values: map`. The compiler binds the modifier like `->use(...)`, and it replaces the placeholder members and the empty `index()` with what it finds in the entry's module graph, so no library code runs.

```kscript fragment
routes {
    get("/books/:id", show)->name(bookPage)
    group("/admin") { get("/books", manage)->name(adminBooks) }
}
echo routes.url(bookPage, id: 7)     // /books/7
```

| Rule | Detail |
| --- | --- |
| Names | A bare word in `->name(word)`. Each becomes a member of the library's enum, so any module in the program can write `routes.url(bookPage, ...)` with completion |
| Index | `index()` returns `{word: {call, args}}`. `args` holds the literal arguments of each enclosing `group` and then the child. A non-literal argument reports `KS_ROUTE_NAME` at the name. A repeated word reports `KS_DUPLICATE` |
| Calls | Labels the function does not declare become its `values` map: `url(bookPage, id: 7)` is `url(bookPage, values: {id: 7})`. Passing both reports `KS_ARGUMENT`. A `self` method whose first parameter after `self` is the enum follows the same rule, such as `ctx->redirect(bookPage, id: 7)`. A label the function declares, such as `status:`, is never a path value |
| Checks | An unknown word is `KS_NAME`. With a literal word, a `:param` segment missing from the labels or a literal `values` map is `KS_ROUTE_PARAM`. A `values` held in a variable is checked when the call runs |
| Limits | At most 256 names. Extra labels are evaluated after the declared arguments, so side effects can run in a different order than written |
| Editor | Completion reads the same graph without running the library. In a module the entry imports, the editor links through that entry |

The [tests](../tests/named_routes.rs) cover both backends, diagnostics with spans and offline completion.

## Blocks of a generic type

A fenced block labelled with a library's alias is read by that library's `docblock`. Given where `alias.Name<Node, Edge>` is written, such as a variable or a parameter, its nodes and edges are also checked and converted to those types:

````text
let roads: graph.Graph<City, Road> = ```graph
London -- Bath (115)
```
````

The library takes part by exporting two ordinary functions, `docblockParts(parsed): list`, which gives the nodes and the edges, and `docblockOf(parsed, nodes: list<N>, edges: list<E>)`, which builds the typed value. Both take what `docblock` gives, and `docblockOf` declares `alias.Name<N, E>`, its own two type variables in order, as its result (`KS_SIGNATURE`). The whole result is then checked against the wanted type, as after any call of a generic function. The checks are those a parsed value gets: an unknown key is dropped, text never becomes a number, and every field of the edge type must be there, a default or a `?` included.

`kscript check` reports a node or edge that fails on its own line. It reads the plain graph spellings `a -- b (2): name value, flag`, with names and values written bare or in quotes without a backslash. Any other line, and rules that run code (`tidy:`, `check:`), are checked when the program runs. Completion offers the members of `Node` where a node goes and the fields of `Edge` where the name of a value goes. Only a block written at that place is converted, not one kept in a variable first.

## Rules for the lines of a block

A library can say what the lines of its fenced block look like, so that `kscript check` and the editor report a mistake before the block is read. The rules are data: the text that a private function `docblockLines` beside `docblock` returns as a fence. It is read from the source and never called:

````text
fn docblockLines(): string => ```text
! An edge needs a node on each side /\s*\w+\s*->\s*/
one-way /\s*\w+\s*->\s*\w+/
two-way /\s*\w+\s*--\s*\w+/
```
````

Each rule is a line: words, a space and a pattern. Each line of a block is matched whole against the patterns in turn, and the first that matches decides. Words after `!` are a problem, reported with the line number (`KS_BAD_BLOCK`). Lines of two different kinds in one block are reported too. A line that no rule matches is left alone, so the rules need not cover everything. They cannot see across lines beyond the kind, such as a name used twice. The first 16 rows count, whether or not each is a rule. A line over 4,096 bytes is not tried, and one check spends a limited amount of work on all its blocks together; what is past it is left to the library.
