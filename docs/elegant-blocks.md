# Elegant library blocks

[Plan](../README.md) · [Language](language.md#typed-blocks-from-libraries) · [Packages](packages.md) · [Security](security.md) · [Roadmap](roadmap.md)

Design plan. Nothing here is implemented. It aims to make routes, environments, models and queries read as declaratively as the [original C# KScript](https://github.com/orimovo/kscript), while framework logic stays in [KScript libraries](https://github.com/orimovo/kscript-libraries) and the core stays small.

**Status labels** follow [AGENTS.md](../AGENTS.md): **agreed** (already decided in a design chapter), **experiment** (proposed, reversible), **open** (needs a decision).

## Finding in one line

The block machinery already exists ([typed blocks](language.md#typed-blocks-from-libraries), [children](language.md#blocks-with-children), [contracts](language.md#library-defined-contracts)). Most chains come from **libraries not using it**, and from four missing pieces: richer handler results, typed handler parameters, function values, and types declared by a block.

The C# version also chained queries (`Post->where(...)->get()`) and environments (`$setup->run()->provide()`). Its elegance came from **types**: model fields as column words, typed handler parameters, typed providers and flags. The proposals copy that, not the chains.

## 1. Side by side

Current native spellings come from `kscript-libraries` at `c69a243`. C# spellings come from the C# `docs/` and tests.

| Pattern | C# KScript | Native today | Proposed native |
| --- | --- | --- | --- |
| Route | `Get(path: /people/{id}, to: @people.page, where: { id: int })` and `fn page(id: int)` | `router.get("/api/books/:id", Route.item)` in a `router.table`, an `enum Route` and `if ctx.name == Route.item` ladders | `get("/books/:id", show)` with `fn show(ctx: routes.Context, id: int): web.Response` |
| Route result | `return $person` or `@view(...)`, any status | Routes block handlers return `string` only. JSON, HTML, status and cookies fall back to the router table | Handler returns `string` or `web.Response`, such as `ctx->json(...)` |
| Group and guard | `Group(prefix: /admin, middleware: auth) { … }` | `gate.group([...], [gate.signedIn(identity->isSignedIn())])`, a precomputed `bool` | `group("/notes", use: signedIn) { … }` with `fn signedIn(ctx: routes.Context): bool` |
| Middleware | `fn secure_headers(request, next)` and `Middleware(use: [...])` | Not expressible. The adapter hard-codes two headers | Out of scope for phase 1. Guards cover access. See F5 |
| Not found | `@find($id) ?? @abort(404)` | `if found.row == null => return ctx->notFound()` | `Book->find(id) ?? throw NotFound "No book {id}"`. The routes `fail` hook maps it to 404 |
| Validation | `fn store(json: NewPerson)`, where the record type validates | `ctx->validate([web.rule("title", maxLength: 128), web.rule("pages", web.Kind.positive)])` then `fields.pages` as `any` | `post("/books", create)` with `fn create(ctx: routes.Context, form: NewBook)` |
| Model | `model Post(unique: [slug]) { title: string(max: 200) }` | `orm.model("books", {id: orm.Field.integer, ...})` next to a duplicate `interface Book` | `model Book(table: "books") { id: int, title: Title, pages: Pages }` gives the schema and the type |
| Query | `Post->where(views: 3)->latest()->limit(10)->get()`, columns checked, SQL on hover | `sql.query("SELECT id, owner, title FROM books WHERE owner = $1 ORDER BY id DESC LIMIT 10", [owner])` | `Book->where(owner: owner)->sortBy(id, descending)->take(10)->rows()` with list verbs and checked column words |
| Migration | `model Visit(auto_create)` and `$db->create_table(Note)` | `sql.migration(1, ["CREATE TABLE ..."], ["DROP TABLE books"])` | `export migration createBooks { create("books") { id() string("title")->unique() } }` from `kscript/migration` (F10) |
| Environment | `environment local(default) { fn build(setup: Setup) => $setup->run(as: site, reload)->provide([MySql]) }` | Same chain inside `fn build`, for example `setup->run(as: script, entry: "main.kscript")->provide([mailpit])` | `environment local(default) { run(as: site, port: 8080, reload) provide(mailpit) }` |
| Provider | `MySql(version: '9.1')`, `Docker(image: ..., read_only)` and `type Redis extends Provider` | String constants plus side maps: `provide([mailpit], images: {mailpit: pin})` | `provide(mailpit(image: pin))`, where a provider is a typed value from an exported function |
| Health check | `check(path: '/up', every: 30s)` | `check(path: "/up", every: 60)` in integer seconds | `check(path: "/up", every: 30s)` as a native duration |
| Deploy | `->deploy(to: Server(host: @env('DEPLOY_HOST')))` | A separate `environment { name: "staging", image: ..., setup: providers {...} }` registration | `deploy(to: docker(image: pin))` inside the run environment. See F13 |
| Config | `->config({ app: { debug: false } })` | `config(settings: {app: {debug: false}})` | No change. It is already declarative |
| Templates | `<if>`, `<match>` and `<layout>` HTML tags | Fenced `html` plus `html.render` text slots | No change. AGENTS.md forbids an XML script dialect |

## 2. Root causes

Counts come from `grep` over the three largest examples: [fullstack](https://github.com/orimovo/kscript-libraries/blob/main/examples/fullstack/main.kscript), [notebook](https://github.com/orimovo/kscript-libraries/blob/main/examples/notebook/main.kscript) and [browser-auth](https://github.com/orimovo/kscript-libraries/blob/main/examples/browser-auth/main.kscript).

| # | Gap | Effect | Evidence |
| --- | --- | --- | --- |
| R1 | A selection block has one handler value type `V`. `kscript/routes` sets it to `string` | Real apps drop the routes block for `router.table`, an enum and `if ctx.name ==` ladders | 31 router calls and 28 name-branch lines across the three examples |
| R2 | Function values cannot be stored or passed (row 2 of [contradictions](contradictions.md), PR #4 open) | Guards are eager `bool`s, so identity is resolved before routing and middleware cannot wrap a handler | `gate.signedIn(identity->isSignedIn())` |
| R3 | No binding from path parameters to typed handler parameters | `ctx.params["id"]` strings and `ctx->id()` helpers | `routes.Context.params: map` |
| R4 | A block `field` contract takes a library enum for the type (`typeName: Kind`) | Models are maps of `orm.Field.*` and repeat the interface | [model example](../examples/blocks/model.kscript), `fullstack/books.kscript` |
| R5 | No field words or named arguments typed by a declared record | Queries are raw SQL strings with positional `$1` | `sql.query(...)` |
| R6 | A typed-boundary failure on `let x: T = value` is fatal (`KS_TYPE` outside a method call) | Validation is rebuilt as `web.rule` lists instead of using interfaces and refinements | [fatal failures](language.md#fatal-failures) |
| R7 | `kscript/run` uses the [named builder](language.md#named-builders) contract (`fn build(setup)`), not children | The chain lives inside `build` although every step is already a `self: Setup` export | `kscript-run/src/index.kscript` |
| R8 | Providers are string constants with side maps | No per-provider completion or checks | `provide([mailpit], images: {mailpit: pin})` |
| R9 | Arrays and unions of user types are unsupported ([public types](language.md#public-library-types)) | `fn rules(): list` and `rows: list` lose completion and checks | `browser-auth` `rules()` |

R8 and the duration change are library-only. R7 needed a small compiler lowering, because CLI discovery reads named builders (see F1). R1, R3, R4, R6 and R9 need compiler work. R2 is in flight. R5 is the largest and stays open.

## 3. Proposed features

Every feature reuses an existing contract hook or adds one hook name. A hook is an exported library function that the compiler binds by name. No route, environment or model word becomes a keyword.

| ID | Feature | Status | Kind | Fixes |
| --- | --- | --- | --- | --- |
| F1 | Named builders accept children | experiment, prototyped | compiler lowering | R7 |
| F2 | One-provider `provide`, inline `image:`, duration intervals | experiment, prototyped | library | R8 |
| F3 | Handler result by static type (`handleText` / `handle`) | experiment, prototyped | compiler hook | R1 |
| F4 | Typed handler parameters from a `param` hook | experiment, prototyped | compiler hook | R3 |
| F5 | Lazy guards as function values | agreed dependency (row 2) + experiment | library after PR #4 | R2 |
| F6 | Catchable typed boundary for input | experiment, prototyped | compiler | R6 |
| F7 | Block-declared types (`model Book { … }` declares `Book`) | experiment, prototyped | compiler | R4, R9 in part |
| F8 | Field words and record-typed named arguments for queries | experiment, C + D + G prototyped, E next | compiler | R5 |
| F9 | `fail` hook maps thrown types to a result | experiment, prototyped | compiler hook | `@abort` |
| F10 | Laravel-style migration blocks | experiment, prototyped | library | raw lists |
| F11 | Query SQL on hover | agreed (A), prototyped | editor | C# `QuerySql` |
| F12 | Named routes and URL generation | experiment, prototyped | compiler + library + editor | C# `name:` and `@route` |
| F13 | Deploy target inside the environment block | experiment, prototyped (option A chosen) | compiler lowering + library | split registrations |
| F14 | Live component block (`live(...) { on("increment") { … } }`) | experiment, prototyped (option A) | library | Livewire lifecycle glue |
| F15 | Route-model binding (`fn show(ctx, book: Book)`) | experiment, prototyped (option A) | compiler hook + library | `find(id) ?? throw NotFound` in every handler |
| F16 | Abilities as functions, `->can(ability)` and `authorize` | experiment, prototyped (option A) | compiler + library | Gates and policies |
| F19 | `///` docs and a closed attribute set (`@example`, `@deprecated(use:)`, …) | **Decided 17 December (user)**, prototyped | parser + dev tools + libraries | Prose "Deprecated:" notes, `//` comments |

| F17 | `bootstrap { routes(…) }` bootstrap across route files | experiment, prototyped (option A) | compiler + loader + editor | `bootstrap/app.php`, `routes/*.php` |
| — | Unquoted paths such as `/people/:id` | open, as in the [roadmap](roadmap.md#first-end-to-end-case) | grammar | — |
| — | Framework logic in libraries, small core, no XML dialect | agreed | — | — |

### F1 · Children for `kscript/run`

**Prototyped (experiment).** Steps listed in a top-level named block lower to the existing named builder. `kscript/run` needs no change.

```kscript
import "kscript/run" as environment

environment local(default) {
    run(as: script, entry: "main.kscript")
    provide([mailpit])
}

environment test(extends: local) {
    without([mailpit])
    run(entry: "checks.kscript")
}
```

| Aspect | Detail |
| --- | --- |
| Why not library-only | CLI discovery, `default`, `extends` and lazy parent evaluation all read the [named builder](language.md#named-builders) (`fn build`). A plain children block is a `let` binding that the registry rejects |
| Lowering | After imports resolve, a top-level `alias name(default, extends: x) { step(...) … }` becomes `fn build(state: S) => state->step(...)->…`. This happens only when the imported library's `block` is exactly `block(name: string, parent: map)`. The pass is [`link_builders`](../src/modules.rs). Only the selected chain runs, as before |
| Limits | At most 48 steps, the parser's chain limit (`KS_SYNTAX`). Steps are calls only, with no body, children or `->` modifiers. The header takes `default` and `extends:` once each. Keep `fn build` for local bindings, or move shared values into a top-level function |
| Editor | Steps are ordinary method calls, so their diagnostics and signatures match the `fn build` form. A malformed step stops the LSP workspace graph, as other link errors do. Showing a diagnostic there instead is a follow-up |
| Security | Unchanged. The lowering produces the same AST as a hand-written builder. Discovery, `--plan`, the command lock and grants stay as in [named environments](packages.md#named-run-environments) |
| Evidence | The builder unit tests and the `run_environment_children_plan_like_builders` command test compare `--list`, both `--plan` outputs and the lock registry. Both forms are identical. Both examples in [examples/run](../examples/run/environments.kscript) are ported. `--list`, `--plan`, `--env test` and `--env mail` plans and lock registries match the old form byte for byte (macOS, VM path) |
| Not yet checked | The standalone build path. `reload` as a bare flag (`run` declares `reload: bool?`, so the examples keep `reload: true`) |

### F2 · Typed providers and durations

**Prototyped (experiment), in `kscript/run` 0.4.0.** The design changed: `mailpit` is already an exported constant, so a `mailpit(...)` provider function would collide with it. `Provider[]` lists are also unsupported (R9). The step keeps one name and takes one provider:

```kscript fragment
environment mail(extends: local) {
    provide(mailpit, image: pin())
    check(path: "/up", every: 30s, timeout: 5s)
}
```

| Aspect | Detail |
| --- | --- |
| Library | `provide` and `without` take `string\|string[]`. `image:` pins one provider and is the same as `images: {name: pin}`. `check` takes `int\|duration` and converts it to whole seconds. Sub-second values such as `1500ms` throw `Validation` |
| Compatibility | Lists, `images:` and integer seconds still work. Plans are byte-identical for both spellings |
| Editor | An unknown provider word is `KS_NAME` at the call. A non-duration such as `every: "soon"` is `KS_TYPE` with a span |
| Security | Unchanged. Inline images pass the same `checkImage` digest check. No new host effect |
| Deferred | Per-provider options such as `postgres(database: ...)` need either a new step name or a typed `Provider` value. Revisit after R9 (arrays of user types) |
| Evidence | [kscript-libraries#3](https://github.com/orimovo/kscript-libraries/pull/3). `libraries/kscript-run/tests/plans.py` adds equivalence assertions and 7 invalid cases. They pass on the VM and standalone with the CI-pinned compiler and this branch. An independent review found nothing blocking |
| Adopted | The catalogue pin includes `kscript/run` 0.4.0. [The managed example](../examples/run/managed/environments.kscript) uses `provide(mailpit, image: ...)` |

### F3 · Handler results by static type

**Prototyped (experiment).** The compiler picks `handleText` or `handle` from each handler's static result. `kscript/routes` 0.3.0-rc.1 sets `V = web.Response`:

```kscript fragment
routes {
    get("/ping") { return "pong" }
    get("/books/:id", show)
}

fn show(ctx: routes.Context): web.Response => ctx->json(books.find(id)->encode())
```

| Aspect | Detail |
| --- | --- |
| Grammar | No change. The optional hook `handleText(self: S, value: string): R` sits beside `handle(self: S, value: V): R`. Each handler binds one hook by its static result. Without `handleText` the compiled code is byte-identical to before |
| Rule | Text (`string`, a refinement of it or a native text type such as `email`) binds `handleText`. Anything else is checked against `V`. Mixing both in one handler is `KS_TYPE` at the return that disagrees, whichever comes first. A nullable or union result is not text and is checked against `V` |
| Library | `kscript/routes` 0.3.0-rc.1: `handleText` keeps the 200 plain-text reply. `handle(value: web.Response)` replies with the response's status and content type and hides a server error's body. `routes.text`, `html` and `json` build the response from a `Context` |
| Editor | Hover and completion do not yet show which hook a handler binds to (open). Mismatches report `KS_TYPE` at the return |
| Security | The reply is still written by a library hook. A 5xx body is dropped, as in `kscript/web`. No new grant or host effect |
| Evidence | `tests/typed_blocks.rs`: both hooks, refined text, return order, nested blocks and wrong hook signatures, on the VM and standalone. `kscript-routes/tests/plans.py` `responses`: text and `web.Response` routes return byte-identical replies, including HEAD. An independent review found no bypass |
| Not yet | Port `notebook` to a routes block (needs F4 for typed parameters). `handle` and `handleText` hover. The release build size is checked against main in the PR |

### F4 · Typed handler parameters

**Prototyped (experiment).** Rules are in [typed handler parameters](language.md#typed-handler-parameters).

```kscript fragment
fn show(ctx: routes.Context, id: int): string => "book " + id->toString()
fn tagged(ctx: routes.Context, tag: slug, page: int = 1): string { … }
```

| Aspect | Detail |
| --- | --- |
| Grammar | No change. Optional hooks `param(self: S, name: string): string?` and `reject(self: S, name: string): R`. Each named-handler parameter after `ctx` is filled by `param(name)` and converted to its declared type |
| Conversion | One new instruction, `Parse`, shared by the VM and standalone. It yields `null` instead of failing, so overflow and malformed text reject. Refinements run the same rule check as a typed boundary |
| Failure | Absent required or invalid text calls `reject`. `kscript/routes` answers 404 for a path parameter and 422 for query input. The handler never runs |
| Editor | Completion in a handler's parameter list offers the `:name` segments of every route naming it, including group prefixes. `kscript check` warns `KS_ROUTE_PARAM` only for a **required** parameter that no path names. Defaulted and nullable parameters usually come from the query. Both need the `lsp` feature (developer builds). Production `check` and `complete` omit them to stay under the 2,000,000-byte budget |
| Security | Conversion uses the typed-boundary checks and the 1 MiB text limit. `slug` rejects `../etc` before the handler. Hooks bind only from the directly imported block library. No grant or host change |
| Compatibility | Inline bodies, parameterless handlers and `ctx.params` are unchanged. A library without `param` keeps the old behaviour |
| Limits | Record and list parameters report `KS_TYPE` (they need F6). Only named handler references bind, not inline bodies. Hook binding with F3's `handleText` is independent: `reject` must return the `handle` result |
| Evidence | [handler parameter tests](../tests/handler_params.rs) cover VM and standalone parity, 6 invalid hook or type cases with spans, the warning and completion. `kscript/routes` 0.2.0-rc.1 adds a `params` HTTP fixture on the locked VM and standalone |
| Next | Port `fullstack` `/api/books/:id` once the catalogue pins `kscript/routes` 0.2.0-rc.1 |

### F5 · Lazy guards

```kscript fragment
fn signedIn(ctx: routes.Context): bool => auth.authenticate(ctx.request)->isSignedIn()

routes {
    get("/health") { return "ok" }
    group("/notes", use: signedIn) {
        get("/", read)
        put("/", update)->use(owner)
    }
}
```

| Aspect | Detail |
| --- | --- |
| Status | **Implemented** (compiler lowering, `kscript/routes` 0.3.0). Decision 17 December: the application calls the guard, as for handler references. Options considered: creator authority (weakens a tested grant rule) and a manifest callback delegation (schema change) |
| Maps onto | A `guardUse(self: Scope, allowed: bool, failure = 403)` hook. `group(prefix, use: check, failure: …)` and `->use(check, failure: …)` lower to `if matches(s) { s = guardUse(s, check(context(s)), …) }` in the application. A guard runs only for a matching route, so `/health` never opens the identity store |
| Editor | Completion offers `use()`, `use:` and the guard's options. Signature help shows `check: function`. Passing a `bool` reports `KS_ARGUMENT`. The `fn(ctx) =>` quick fix is not implemented yet |
| Security | The `KS_GRANT` limit stays for a generic library `apply(f)`: any library `Apply` needs every function value's delegations (fails closed). Guards avoid it because the library never holds or calls the function. The library still decides whether a rejection blocks the handler, as before F5. Independent review: no authority gain. A group parameter that shadows a guard label is rejected |
| Deviation | The middleware `Guard` record stays the decision type. A function guard carries its failure status on the hook (`failure:`), not in a record, because a library cannot call the function |
| Acceptance | A rejected guard answers its failure status and skips the handler. An unmatched path never calls the guard (count calls in a fixture). A guard calling an ungranted adapter fails at lock time |

### F6 · Catchable typed boundary

```kscript fragment
interface NewBook { title: Title, pages: Pages }

fn create(ctx: web.Context): web.Response {
    let data = ctx->input()
    if not data.ok => return ctx->error(data.status)
    let book: NewBook = data.values catch Type => return ctx->unprocessable(err)
    …
}
```

| Aspect | Detail |
| --- | --- |
| Status | **Prototyped** on `feat/f6-typed-input`. See [catchable typed boundary](language.md#catchable-typed-boundary) |
| Grammar | A typed `let` or `var` with an attached `catch` that admits `Type` makes the boundary failure catchable. Without it the failure stays fatal. One addition: the handler of a whole binding may be `=> return value`. `err` stays implicit, as in every expression `catch`, so the sketch's `as err` is not needed |
| Detail | `err` gains `code`, `path` (such as `author.name`) and `expected` (the declared type name). Both name declarations only. `kscript/web` `ctx->unprocessable(err)` answers 422 with them |
| Maps onto | A `Boundary` instruction replaces `Refine` or `Cast` inside the guard on the VM, native and image backends. F4 can reuse `runtime::boundary` for a record parameter such as `form: NewBook` |
| Editor | `book` hovers and completes as `NewBook`, as for any typed binding |
| Security | Same checks and limits. Limits such as `KS_RESOURCE_LIMIT` at depth 48 stay fatal. The failure carries no input text. Extra fields are kept, as before (**open**: whether input binding drops them) |
| Open | Form fields are text. `"12"` for an `int` field fails with `KS_TYPE`, so numeric form fields still need `web.Kind` or F4's text parsing applied per field. Decide with F4 |
| Grant | No `KS_GRANT` dependency. F6 creates no function values, so the PR #4 limit does not apply |
| Acceptance | ✅ Valid input yields a typed value. ✅ A missing field, a refinement breach and a wrong type each produce `err.path`. ✅ Without `catch`, the same input still fails with a fatal code (`KS_FIELD`, `KS_REFINEMENT` or `KS_TYPE`) |

### F7 · Block-declared types

**Prototyped (experiment).** See [block-declared types](language.md#block-declared-types).

```kscript fragment
import "kscript/orm" as model

model Book(table: "books") {
    id: int,
    owner: string?,
    title: Title,
    pages: Pages,
    days: int = 0
}

fn encode(book: Book): string => json.encode(book)
```

| Aspect | Detail |
| --- | --- |
| Grammar | A typed field may add `= literal`. A type annotation may name `alias.Book.Field`. The library opts in with `field(self: S, name: string, type: FieldType): S`. It exports `FieldType` as `{name, nullable, refinement, default}`, and the compiler fills one per field. The design said "compiler-supplied". A library-declared interface keeps the core free of a built-in record and gives the same checks |
| Lowering | [`block_types`](../src/modules.rs) runs beside `link_builders`. A top-level block with a capitalised name adds `interface Book` and `enum Book.Field` after the block statement. The existing declaration, refinement and boundary checks then apply unchanged. `export model Book` exports both |
| Model value in functions | Functions cannot capture script-level bindings, so a non-exported block also lowers to a private factory `fn Book()`. An unbound `Book` in a function body calls it. Route handlers and `fn route()` can run `Book->…` |
| Editor | Type completion, hover and go-to-definition use the same lowering. Definition points at the name in the block header. `kscript describe` lists both types |
| Security | The descriptor is data built from type names and checked literals. The library never sees source or executes field types. Defaults reuse the exported-constant check, so calls, interpolation and collections are refused. Locks, grants and host access are unchanged |
| Limits | Records require every field, as other interfaces do. The default is library data, not a record default. `models.Book.Field.title` is not an expression yet. Lowercase or function-local blocks declare no type |
| Evidence | [Block tests](../tests/typed_blocks.rs) and [contract tests](../tests/contracts.rs) on the VM and standalone. The [LSP test](../tests/lsp.rs) covers hover and definition. `kscript/orm` gains the block in kscript-libraries (paired draft PR) |
| Acceptance | `let b: Book = {...}` is checked statically and at dynamic boundaries (`KS_FIELD`). `Book.Field.title` exists. A field type that is not a type reports `KS_TYPE` at the field. A duplicate field still fails with `KS_DUPLICATE` |
| Next | F8 uses `Book.Field` for column words. F10 `createTable(Book)` can read the descriptors, including defaults |

### F8 · Field words and record-typed named arguments

```kscript fragment
let recent = Book->where(.owner == user)->sortBy(.id, descending)->take(10)->rows()
Book->where(id: id)->update(days: plan)
```

**Decided 17 December: mechanism C with spellings D and G now, and E (dot predicates) next.** The user first chose C, then asked for dot notation and more options, then confirmed this order. C, D and G are prototyped on `feat/f8-on-f7` (separate PR, after F7). The section below keeps the options that were weighed.

#### What C# did

C# declared query methods with four receiver-bound type forms. They were metadata strings that the analyser read, not general generics ([`SelfType.cs`](https://github.com/orimovo/kscript/blob/master/KScript.Syntax/Metadata/SelfType.cs), [`DataColumns.cs`](https://github.com/orimovo/kscript/blob/master/KScript.Language/Analysis/DataColumns.cs)).

| C# form | Meaning | Example |
| --- | --- | --- |
| `Self` / `Self?` / `Self[]` | The receiver's record type | `->find(id): Self?`, `->get(): Self[]` |
| `column: Self.fields` | One field name, written bare | `->order_by(total: desc)`, `->sum(total)` |
| `values...: Self` | Field names and values, each checked against its field | `->where(status: 'paid')` gives `KS5012` for `total: 'lots'` |
| `Self[column]` | The type of the field that `column` names | `Order->value(total)` is a `number` |

It also turned lambdas into SQL (`->where(fn(o) => $o.total > $big)`). Values became parameters. Unsupported parts were a `Query` error.

#### Two layers

A **mechanism** decides how the model's type reaches a library parameter (A, B, C). A **spelling** decides what the caller writes (D to J). Every spelling needs one mechanism.

| Mechanism | Library signature | Gain | Cost |
| --- | --- | --- | --- |
| **A** · light generics | `fn where(self: Query<M>, match: partial M): Query<M>` | General. Other libraries (cache, search, forms) can reuse it | User-visible generics, `partial` and inference in every chain. The largest type-system change. Editor and diagnostics must explain `M` |
| **B** · per-model specialisation | Unchanged `self: Query`. The compiler clones each verb per model | No new syntax for library authors | Binary grows with models × verbs. The library still needs a marker saying which parameter takes fields. Diagnostics point at clones |
| **C** · receiver-bound `Self` forms (C# port) | `fn where(self: Query, values: Self): Query`, `fn sortBy(self: Query, column: Self.Field, descending?: bool)`, `fn rows(self: Query): Self[]` | A closed set of forms, not generics. One compiled function per verb. The chain stays statically readable for F11 | **Prototyped and measured:** +9,504 bytes on the production musl CLI. A query value carries a static model tag through verbs that return the library's own types |

With C, at run time the library receives ordinary data: a map of checked values, and `Book.Field` members for columns. No library code runs in the editor.

#### Spellings

| Option | Example | Compiler cost and size | Editor | F11 hover |
| --- | --- | --- | --- | --- |
| **D** · leading-dot field word | `Book->where(owner: user)->sortBy(.title)` | No grammar change: `.title` already parses as a shorthand callback. Where a `Self.Field` is expected, the compiler reads it as a word and never compiles it. It resolves against the receiver's model (F7 `Book.Field`). A local `title` cannot capture it, unlike a bare `title`. **Prototyped** inside C | `.▏` completes the model's fields | Static column: `ORDER BY title` |
| **E** · dot predicates | `Book->where(.owner == user and .pages > 100)` | Grammar change. Today the shorthand covers only a property chain, so `.owner == user` parses as `(.owner) == user` and is `KS_ARGUMENT`. Extend it to the whole argument expression, where every leading `.x` reads the same item. For a `Self.Where` parameter, the compiler lowers a closed subset to a predicate data tree: comparisons, `and`, `or`, `not`, `in`, `null` and `??`. Anything else is a compile error. Values become bound parameters. Medium cost, unmeasured, likely several KB | `.▏` completes fields. Operators are checked against field types | Best fit. The tree is static, so hover prints `WHERE owner = ? AND pages > ?` exactly |
| **F** · implicit member for any enum (Swift `.site`) | `mode(as: .site)`, `sortBy(.title)` | Generalises D to every enum-typed parameter, which fixes the bare word versus local clash for the whole language. Small. Needs its own language decision | Members complete after `.` | Same as D |
| **G** · record-typed named arguments | `Book->where(owner: user, pages: 3)` | C's `values: Self` collector. **Prototyped.** Equality and `null` only | Field labels complete | Static: `owner = ? AND pages = ?` |
| **H** · `it` lambdas | `Book->where(fn(b) => b.owner == user)` | The same lowering as E, with a named parameter. Function values exist, but a database cannot run a KScript function, so the compiler must still lower the body to data. E is sugar for H | Fields complete after `b.` | Same as E |
| **I** · symbol keys | `sortBy(:title)` | A new token kind, checked against the model only through C. Small grammar cost, no gain over D | Needs a new completion trigger | Same as D. Not recommended |
| **J** · typed field projection | `sortBy(Book.Field.title)` | Works after F7 with no new code, because it is an ordinary enum member | Existing enum completion | Same as D. Verbose, so best as a fallback spelling |

**Outside a query**, D is today's list shorthand (`users->sortBy(.createdAt)`). E would make `xs->filter(.a > 1 and .b == user)` valid for lists too, running as an ordinary function. Today that is `KS_ARGUMENT`, so no valid program changes meaning.

#### Sub-decisions

| Question | Options | Recommendation |
| --- | --- | --- |
| Verbs | List verbs (`sortBy`, `take`, `skip`, `first`, `count`), SQL-style `orderBy`, or C# names (`order_by`, `limit`, `get`) | **List verbs.** They already exist on lists, so a query and a list read the same |
| Terminal | `rows()`, `get()`, `all()` or implicit | **`rows()`.** A query stays a value until read, as in C# |
| Receiver | The model `Book` or a lowercase table value `books` | **`Book`**, the F7 model value. A function cannot read a top-level model today (`KS_NAME`), so handlers need `export model Book` and `models.Book()` until a module-level model constant exists |

#### Decision

**Mechanism C with spellings D and G now, and E next for comparisons.** The query then reads `Book->where(.owner == user)->sortBy(.title)->take(10)->rows()`. D and G are already prototyped. E brings the C# lambda reach with dot notation and gives F11 an exact `WHERE` clause. It needs its own grammar change, predicate lowering and security review. H is the explicit form of E. F is a language-wide follow-up. I is not recommended.

**Next step: E.** It is a separate change after the C, D and G PR. It needs a grammar change so a leading `.x` in an argument expression reads the same item, a compiler step that lowers a closed predicate subset to data, an `IN` list and `null` rule, and its own security review. F11 hover can then print an exact `WHERE`. Size is measured against the 2,100,000-byte budget.

| Aspect | Detail |
| --- | --- |
| Security | Values are always bound parameters. Columns are model `Field` members, never text. An E predicate is data built by the compiler from a closed subset, never a function run by the database. Raw `sql.query` remains for reviewed statements |
| Prototype evidence | Branch `feat/f8-on-f7`: `tests/queries.rs` (VM and standalone). An independent review executed nine cases. The six defects it found are fixed with regressions |
| Depends on | F7 (`Book` and `Book.Field`) |

**Prototyped (experiment)** for C, D and G, on top of F7 (PR after F7). E is next.

| Aspect | Prototype |
| --- | --- |
| Library forms | `values: Self` collects the named arguments that are model fields into one map. There is no rest syntax, because `match` is a keyword and a collector needs no new grammar. `column: Self.Field` takes a field word. Results are `Self`, `Self?` or `Self[]`, which is `list` until R9. Only exports whose first parameter is `self` may use them. A default on a `Self` parameter is `KS_DEFAULT` |
| Binding | `Self` binds to the model whose block value starts the chain. The model survives verbs that return an interface of the same library (`Query`) and `let q = …` bindings. Inside the library body, `Self` is `map` and `Self.Field` is `string` |
| Values | Each field is checked against its declared type. `null` is always allowed for `IS NULL`. Lists (`IN`) are not supported yet |
| Field words | `.id` or a bare `id`. A local binding wins over the bare word, and its type must then match the enum |
| Diagnostics | A wrong value is `KS_TYPE` at the value. An unknown field is `KS_LABEL`. An unknown `.word` is `KS_ENUM`. Fields split by the verb's own parameters are `KS_ARGUMENT`. A receiver without a model rejects field labels with `KS_LABEL` |
| Security | Values are always data. A column reaching the library is a member of the model's `Field` enum. The library never sees source code. Grants and locks are unchanged. Raw `sql.query` remains for reviewed statements. An independent review executed nine cases on the VM and standalone. Fixed with regressions: extra keys through an explicit `values:` (now `KS_ARGUMENT`), a stale model after `var` reassignment, a function-local block taking the top-level model's name, a field named like a verb parameter (`KS_ARGUMENT`), duplicate field labels (`KS_DUPLICATE`), a library type named `Self`. Known and kept: `Self` and `Self[]` results are unchecked data until R9, and a `Self` collector inside a choice group is `KS_MISSING`. Not run: fast build, Windows, the LSP path |
| Size | Production musl CLI (`--release --no-default-features`, x86_64 musl, rust-lld). Main `0539c6b` (with F7): 1,999,176 bytes. With F8: 2,008,808 (F8 +9,632, `.text` about +7,800). The budget is 2,100,000 |
| Evidence | [`tests/queries.rs`](../tests/queries.rs) runs valid chains on the VM and a standalone build, and checks the codes and spans above |
| Gaps | A declared function cannot read the model value yet (`KS_NAME`). F7 owns the fix. Also missing: exported models, editor completion for `where(▏` and `.▏`, lists and comparisons, `kscript/orm` verbs and the `fullstack` port |

### F9 · `fail` hook

**Prototyped (experiment).** The hook takes `err: map`, the value `catch as err` binds, because there is no `Failure` type.

| Aspect | Detail |
| --- | --- |
| Grammar | Optional hook `fail(self: S, err: map): R`, with `R` from `handle`. A catchable failure thrown by a handler goes to `fail` instead of stopping the program |
| Lowering | One `Guard` around each selected handler, including a named handler's call, in [`block_child`](../src/compiler/scoped.rs). The failure path clears handler locals and calls `fail(state, err)`. Without the hook nothing is emitted |
| Routes | `NotFound` → 404, `Validation` → 422, `Forbidden` → 403. Anything else → 500 with no message body |
| Security | The response body never echoes `err.message` by default. Fatal codes such as `KS_GRANT` stay fatal |
| Acceptance | `?? throw NotFound` answers 404. An uncaught `KS_DIV_ZERO` still stops the worker, as [fatal failures](language.md#fatal-failures) require |
| Library | [kscript-libraries#5](https://github.com/orimovo/kscript-libraries/pull/5): `kscript/routes` 0.2.0 adds `fail` and the F4 `reject(self, name)`: 404 for a path parameter, 422 otherwise. Old compilers ignore both, because neither returns `Scope` |
| Evidence | `fail_hook_*` tests in [typed blocks](../tests/typed_blocks.rs) (valid, fatal, absent hook, guard balance, nested blocks, five bad signatures, completion). An independent security review executed fatal codes and guard balance on both backends and found nothing blocking. The routes `failures` HTTP fixture answers 200, 404, 422, 403 and 500 with no message body on the locked VM and standalone (macOS). `KS_DIV_ZERO` closes the connection without a response on both |
| Not yet checked | Linux and Windows. Interaction with F3 `handleText` and F4 `param`: both run inside the guard, so F4 must call `reject` before a conversion can throw |

### F11 · Query SQL on hover

```kscript fragment
let recent = Book->where(owner: owner)->sortBy(id, descending)->take(10)->rows()
// hover on ->rows(): SELECT * FROM books WHERE owner = ? ORDER BY id DESC LIMIT ?
```

**How C# did it.** `KScript.Language/Features/QuerySql.cs` at `401e96c2` (242 lines) is a sketch in the language server. It walks the chain back to a model, then maps 25 hard-coded verb names (`where`, `latest`, `find`, `count`, …) to clauses. Values print as `?` and anything it cannot follow prints as `…`. Hover labels it "The SQL, roughly". Only calls whose metadata role is `Records` get it. `DataAnalysisTests.cs` pins the sketch's text, not the SQL that `KScript.Data` sends, so the two are maintained separately.

| | A · Library-declared template | B · Compiler query IR |
| --- | --- | --- |
| Idea | Each query verb export declares a closed-form clause template as a string literal, for example `WHERE {match}` or `ORDER BY {column} {descending?DESC}`. The editor reads the literal without evaluating it and fills it from the call's syntax | The compiler knows the query verbs and builds an IR. Hover prints it. Either the runtime also lowers that IR to SQL, or hover alone uses it, as in C# |
| Runs library code | No. A literal is data | No |
| Matches the SQL sent | Only if the library's tests render each template and compare it with its own generated SQL. Drift stays the library's bug | Exact only if the runtime uses the IR. Otherwise it drifts like C# |
| Core size and scope | A small template reader and a fixed placeholder set in the LSP. Verbs, dialect and table naming stay in `kscript/orm` | ORM verbs, clause order and dialect enter the core. This conflicts with [AGENTS.md](../AGENTS.md) "keep framework logic in libraries" and the 2,000,000-byte CLI budget |
| Other ORMs | Any library can opt in | Only the verbs the compiler knows |
| New verb | Library release only | Compiler release |
| Security | Template text is untrusted. It is parsed with a closed grammar, length-bounded and shown as plain text, never interpreted. An unknown placeholder prints `…` | No new untrusted input |
| F8 coupling | Needs the receiver's model and field words from F8 (`partial M`, `M.Field`) to fill `{match}` and `{column}` | Same, plus the compiler must own F8's verb list |

**Decision (17 December): A.** The user chose library templates. ORM knowledge stays in the library and the core gains no runtime code. Hover shows a declared shape, not the exact statement. Library tests close that gap by rendering each template next to the SQL the library sends.

**Prototype.** A library opts in with a single-quoted string constant per verb. Single quotes keep `{…}` literal.

```kscript fragment
export fn where(self: Query, match: map): Query => ...
export const whereSql: string = 'WHERE {match}'
export fn sortBy(self: Query, column: string, descending: bool = false): Query => ...
export const sortBySql: string = 'ORDER BY {column} {descending?DESC}'
```

| Rule | Prototype behaviour |
| --- | --- |
| Carrier | `export const <verb>Sql: string`. The compiler already accepts only literals there. The editor parses the declaration and takes the string. It never evaluates or calls library code |
| Chain | Hover on any verb shows the chain from its root up to that verb. Links are calls that the compiler resolved to one library export: a qualified root such as `q.table('books')`, then `->verb` calls. A verb without a constant is skipped |
| Clauses | A template starts with `SELECT`, `FROM`, `WHERE`, `ORDER BY`, `LIMIT` or `OFFSET`. Filters join with `AND`, orders with `,`. A later `SELECT` or `LIMIT` replaces an earlier one. Without a `FROM` there is no SQL |
| `{match}` | Named arguments that are not declared parameters, or the keys of a map literal argument. Each becomes `name = ?`. A list becomes `IN (…)` and `null` becomes `IS NULL` |
| `{param}` | A declared parameter. A bare unbound word, a `.field` shorthand or an identifier-shaped string literal prints as a word. Any other value prints `?` |
| `{param?TEXT}` | `TEXT` when the flag is passed bare or as `param: true`. Otherwise nothing |
| Bounds | Template up to 256 bytes, chain up to 48 links, up to 32 arguments, filters and orders, words up to 64 bytes, each clause up to 4,096 bytes. Each library module is analysed once per hover. Identifier-shaped string literals and bare words from the call print as written, so a token-shaped literal in an argument can appear in hover. All other values print `?`. Text outside placeholders allows only ASCII letters, digits, spaces and ` _,.*()=<>!?`. A template outside the grammar is ignored. An unknown placeholder prints `…` |
| Compiler change | Under the `lsp` feature only, `->verb` calls resolved to an imported `self` export are recorded for the editor, as policy methods already were. Hover and go-to-definition now reach those exports. The production CLI does not include the `lsp` feature |
| Tests | Renderer unit tests in `src/lsp/sql.rs`. The offline LSP test `query_chain_hover_shows_sql_from_library_templates` in `tests/lsp.rs` uses a local fixture library. It covers a full chain, a partial chain, a skipped verb, a forged template, an unknown placeholder, and that no value or backtick reaches hover |

| Follow-up | Depends on |
| --- | --- |
| `Book->where(owner: owner)` with the table from the model, through `...match: Self` and `.field` words | F7 and the F8 decision (PR #9 recommends `Self` forms) |
| `kscript/orm` declares `<verb>Sql` constants, and its tests compare the rendered templates with the SQL it sends | F8 query verbs in the library |
| Lambda conditions (C# `where(fn(p) => …)`) | Out of scope. F8 starts with equality only |

### F12 · Route index (decided: A, bare words)

**Experiment, prototyped.** You chose option A with bare-word names. The compiler pass is `modules/index.rs`, the `url` lowering is `compiler/index.rs`, and the library side is `kscript/routes` 0.1.3. See [named children](language.md#named-children-and-a-program-index) for the rules. Not yet done: group name prefixes, a `kscript describe` listing, and indexes for more than one entry.

```kscript fragment
routes {
    get("/books/:id", show)->name(bookPage)
    group("/admin") { get("/books", manage)->name(adminBooks) }
}

fn card(book: Book): string => "<a href=\"{routes.url(bookPage, id: book.id)}\">{book.title}</a>"
```

**Open.** The question is where the name → path index lives, how the editor reads it offline, and how names are checked at compile time.

**C# evidence** (`~/Orimovo/kscript` at `401e96c2`, read-only):

| Aspect | C# behaviour | Source |
| --- | --- | --- |
| Name | Quoted text, `name: 'people.page'`. A `Group` or `Routes` name prefixes it | `docs/http.md` "Named routes" |
| Index | Built at runtime from the route files when the app loads. Names must be unique | `KScript.Http/Routing.cs` `Url` |
| Unknown name | Runtime `Argument` error with "did you mean" | `Routing.cs:510` |
| Editor | Completion re-parses the project's route files syntactically (`http.routes` setting or `routes`, `api`, `routes/web`, `routes/api`) and collects `name` attributes. No code runs. No diagnostic for an unknown name | `KScript.Language/Features/RouteCompletions.cs`, `AcceptedValues.cs:179` |

**Native constraint.** A routes block is a [selection](language.md#blocks-with-children): per request it stops at the first match and skips later children. Running the block cannot build a full table, so `url()` needs a table built from source.

| Option | Index lives in | Editor reads it | Compile-time check | Cost |
| --- | --- | --- | --- | --- |
| **A · Program index (recommended)** | The compiler's linked module graph. A link pass (like `link_builders`) collects every `->name(x)` with its literal path and group prefixes across the entry's graph | The LSP already links each granted entry's graph offline ([workspace](../src/lsp/workspace.rs)). The same pass runs there. No library code runs | Unknown name `KS_NAME`, duplicate name `KS_DUPLICATE`, missing path parameter `KS_ROUTE_PARAM` (shared with F4), each with a span | One link pass, one modifier hook, one synthesised enum. No file format |
| B · Generated file | A `routes.index` file written by `kscript check` or build | Editor reads the file | Only after regeneration. Stale between edits | New file format, staleness, generated file in Git or ignored |
| C · Editor scan (C# port) | Nowhere. Runtime table in the library | LSP scans route blocks for `->name("...")` text | None. Runtime error only | Small, but a second, editor-only model. Breaks "one semantic model" ([docs/llm.md](llm.md)) |

**Recommendation: A.**

| Aspect | Detail |
| --- | --- |
| Library hooks | `modifyName(self: S, name: RouteName): S` opts a block into `->name(x)`. `url(name: RouteName, …): string` is the generator. `RouteName` is a compiler-supplied enum, as F7 supplies `FieldType`. A library without `modifyName` gets no index |
| Names | Bare camelCase words, members of `RouteName`, so [contextual enum members](language.md#contextual-enum-members) give completion and checks. A group can prefix with `group("/admin", name: admin)` → `admin.books` (follow-up, not in the first cut) |
| Scope | Program-wide: one index per entry graph, so a view module imported by the routes module can still name a route. Two entries keep separate indexes |
| Paths | `->name` requires a literal path and literal group prefixes. A computed path reports `KS_ROUTE_NAME` (proposed) |
| `url` lowering | With a literal name, the compiler checks named arguments against the path's `:params` and lowers to `url(pattern, values)`. Extra named values become the query string, as in C#. Values are percent-encoded by the library |
| Agents and docs | `kscript describe` lists the index (name, method, pattern, params) for [agent tools](llm.md) |
| Security | The index is data from source. No library code runs during check or in the editor. `url` builds a relative path only and never takes a host, so it cannot create an open redirect |
| Acceptance | `url(bookPage, id: 7)` gives `/books/7` on the VM and standalone. Unknown name, duplicate name and missing `id` each fail at compile time with a span. Offline LSP test: completion after `routes.url(` lists `bookPage` and `adminBooks` from another module, with no network and no library execution |


### F10 to F13

| ID | Sketch | Status and decision needed |
| --- | --- | --- |
| F10 | `export migration createBooks { create("books") { id() string("title")->unique() } }` with nested `create`, `table`, `up` and `down` blocks, plus `createTable(Book)` after F7 | **Prototyped** in `kscript/migration` 0.1.0-rc.1 ([kscript-libraries#4](https://github.com/orimovo/kscript-libraries/pull/4)). Steps are recorded as data, and `migration.plan(list, dialect)` renders SQLite or PostgreSQL for `sql.migrate`, `sql.verify` and `sql.rollback`. Without `down()` the plan reverses `create`, added columns and renames. A hand-built `Migration` map is revalidated when the plan renders. `sql.dialect()` is new in `kscript/sql` 0.1.0-rc.3. SQLite `ADD COLUMN` needed `printf` on the service allowlist. Checks: `tests/migration.py` migrates, verifies and rolls back on the locked VM and standalone (SQLite). An independent review of the first draft found no bypass of the provider checks, and its findings are fixed. Not yet: PostgreSQL locally, `createTable(Book)` (F7), a `kscript migrate` command (overlaps F13) |
| F11 | Hover shows `SELECT … WHERE owner = ?` for a query chain | Agreed: library templates (A). Prototyped. See [F11](#f11--query-sql-on-hover) |
| F12 | `get("/books/:id", show)->name(bookPage)` and `routes.url(bookPage, id: 7)` | Experiment, prototyped. See [F12](#f12--route-index-decided-a-bare-words) |
| F13 | `deploy(to: docker(image: worker()))` as a child of `environment` | Prototyped. See [F13](#f13--deploy-inside-the-environment-block) below |

### F13 · Deploy inside the environment block

**Prototyped (experiment).** Option A was chosen on 17 December. Spelling, from [examples/deploy/blocks.kscript](../examples/deploy/blocks.kscript):

```kscript
import "kscript/run" as environment
import "kscript/docker" as docker

fn worker(): string => "registry.example.org/team/worker@sha256:" + "a"->repeat(64)

environment production(default) {
    run(as: site, entry: "web.kscript", port: 8080, restart: "unless-stopped")
    deploy(to: docker(image: worker()))
}

environment staging(extends: production) {
    run(port: 8081)
    deploy(to: docker(image: worker()))
}
```

**What exists today.** Most of the pieces are already in place:

| Piece | Today |
| --- | --- |
| One block carries run and deploy | Already possible. `kscript/run` has a `deploy(self: Setup, to: Plan)` step, and its manifest handler `plan` serves `kscript deploy`. `kscript run` and `kscript deploy` read the same registry and the same `kscript.command-deploy.lock` |
| Docker registrations | A second provider for the same `deploy` command and file. `environment { name: "staging", image: ..., port: ... }` registers a target with `kscript/docker` as its provider |
| The blocker | `deploy(to:)` takes a **rendered** `Plan`, and Docker renders from the setup: `docker.deploy(name, docker.target(setup, image))`. A child step cannot name the setup being built, so the children form cannot write it. Only `fn build` with a `let` can |

**Options**

| | A · state-passing lowering (recommended) | B · function value | C · keep separate registrations |
| --- | --- | --- | --- |
| How | `link_builders` rewrites `deploy(to: docker(args))` to `let #to0:docker = state->…; #to0:docker->deploy(to: docker.destination(setup: #to0:docker, args))`. It applies only when `docker` is a direct import that declares the same `deploy` command. The provider adds one hook, `destination(setup: Setup, …): Plan` | `docker(image:)` returns `fn(Setup): Plan`. The `deploy` step calls it with `self` | Docker blocks gain `extends: local` to inherit a run setup. No run-side change |
| Compiler | Small lowering in [`src/modules.rs`](../src/modules.rs) next to F1 | None, after [function values](contradictions.md) (PR #4) | Discovery reads `extends:` across providers |
| Libraries | `destination` hook in docker, fly, kubernetes, server and systemd | Same five, returning a function | Docker only |
| Waits on | Nothing | PR #4 and its `KS_GRANT` limit (see F5). Typed function values across libraries | Nothing |
| Equivalence | Same AST as hand-written `fn build` with `let`. Plans and lock registries match byte for byte, as in F1 | Plans match. A child whose parent was rendered needs its own `deploy` (already true) | Plans match. Not the target spelling |
| Risk | One more lowering rule. Inside `to:` the alias call means `destination`, not `block` | Runtime functions in plan state, which is serialised between chain links | Two ways to declare a target stay forever |

**Why A (the user asked for the most extendible option, 17 December)**

| Criterion | A | B | C |
| --- | --- | --- | --- |
| Third-party provider needs no compiler change | **Yes.** Any library that is a pinned `deploy` command provider and exports `destination(setup, …)` plugs in. The compiler knows no provider names | Yes, once function values are usable across libraries | Yes, but each provider re-implements inheritance |
| Composes with run steps and inheritance | **Yes.** The hook sees the setup after every earlier step and after `extends:`. Later steps still run | Yes | Weak. Needs cross-provider `extends:` in discovery |
| Future destinations (several `deploy` steps, new kinds) | Each `to:` alias lowers independently, so more destinations need only more providers | Same | Poor |
| Blocked by | Nothing | PR #4 and its `KS_GRANT` limit: a generic `apply(f)` fails to lock once the app creates a function value that uses a granted library. Unblock by resolving that limit without widening grants (F5 has the same dependency) | Nothing |

**Moving from A to B later is not breaking.** The user spelling `deploy(to: docker(image: pin))` is identical. Only the provider-side hook would change, from `destination(setup, …): map` to a function returning `fn(Setup): Plan`. The lowering can keep calling `destination` and treat a function result as B, so both can coexist for one prerelease.

**Decisions for A (implemented)**

| Question | Proposal |
| --- | --- |
| May one block carry run and deploy? | **Yes.** It already can. `kscript run` ignores `destination`. `kscript deploy --env NAME` uses the `kscript/run` handler `plan`, which re-checks the program allow-list (`docker`, `kubectl`, `flyctl`, `ssh`) and argument conventions |
| Command-provider discovery | Unchanged for targets. A run block is still one target owned by `kscript/run`. The destination is **not** a second registration, and `--list` is unchanged. Discovery reads the alias from the lowered binding name |
| Destination consistency | A lowered `to:` alias must be a direct import of a `deploy` command provider, otherwise `KS_IMPORT` (reported on the whole block). This keeps the children form consistent. It is **not** the security boundary: a hand-written `fn build` could already call any imported `destination`. The boundaries are the `kscript/run` program allow-list, pinned library sources and the command lock |
| Old Docker registrations | Kept for one prerelease. A project may mix both forms. Names stay unique across the registry (`KS_COMMAND_CONFLICT`) |
| Grants | No new host effect. Planning stays a pure graph under the plan deadline. Execution still needs a matching lock, `--exec ABSOLUTE_FILE` and one `--pass-env` per required name. `KSCRIPT_ENV=prod` and omitted development packages still disable the command |
| Lock | The destination library's sources are already in the graph, so they are pinned in `kscript.command-deploy.lock`. Changing the destination version drifts the lock. The registry matches the `fn build` spelling. A switch from Docker registrations changes the target's `provider` to `kscript/run`, so it needs one `--lock` refresh |
| `kscript run` | Evaluates the destination render, because it is part of the chain. Rendering is pure, but an invalid destination fails `kscript run --plan` too. Keep `deploy` last or move it to a child that only deploys |
| Limits found in review | Several `deploy` steps in one block: the last wins, and every destination is still rendered and validated. The qualified form `kscript kscript/run --list` rejects a F13 block (`KS_IMPORT`), so use `kscript run` or `kscript deploy`. The editor path was not checked |
| Inheritance | `block` resets `destination` for a child, as today. A child must repeat `deploy(to: …)`. This stops a parent's rendered paths from leaking into a child |
| Security review | Required ([AGENTS.md](../AGENTS.md#security-review)). Cover: a `to:` alias that is not a direct provider, an unpinned or drifted destination manifest, a destination returning a program outside the allow-list, a child without `deploy`, and `kscript run` refusing a deploy-only target |
| Hook | `destination(setup: S, …)` with a required first parameter `setup`. The lowering applies only to a `to:` argument whose value calls a directly imported alias that exports it. Otherwise `alias(...)` stays an unknown function (`KS_CALL`) |
| Library | `kscript/docker` 0.3.0, `kscript/fly`, `kscript/kubernetes`, `kscript/server` and `kscript/systemd` 0.2.0 export `destination`. Each takes its registration settings without `name`. The setup supplies the name and, for sites, the port. `kscript/run` is unchanged |
| Evidence | `deploy_destination_children_plan_like_builders` compares `--list`, the lock registry and both `run --plan` outputs with the `fn build` spelling, and both `deploy --plan` outputs with Docker registrations. All match. It also covers a child without `deploy`, an alias without the hook, an invalid image (also under `kscript run`), a hook from a non-`deploy` library (`KS_IMPORT` for `--list`, `--lock` and `run`) and a disallowed program. `documented_deploy_blocks_register_and_plan_without_execution` plans [blocks.kscript](../examples/deploy/blocks.kscript) identically to the registration example. In the libraries checkout, `tests/destinations.py` compares all five providers with their registrations and dispatches to mock executables. macOS only. Mock dispatch only, no real deployment |
| Size | Production CLI (`x86_64-unknown-linux-musl`, local `rust-lld` build): 1,989,448 → 1,992,456 bytes (+3,008) |
| Not yet checked | Linux CI. Standalone builds of a deploying environment. Libraries CI pins an older compiler, so `tests/destinations.py` is not wired into it yet |

## 4. Web layer: live components, routes and policies (F14–F16)

**Experiment, prototyped 17 December.** Goal: a web layer as streamlined as Laravel's, reusing the selection-block hooks (F3, F4, F5, F9, F12) and adding no keyword. Laravel is the reference, not the template.

| Area | Native before | Laravel | Recommended (prototyped) |
| --- | --- | --- | --- |
| Live component | `live.open` → `saved` → `refresh` → `reply`, plus a `ctx.name` ladder | `class Counter extends Component { public $count; function increment() {…} }` and `wire:click="increment"` | `live(ctx.request, component: ui(row), token: t, revision: row.revision) { on("increment") { … } on("rename", rename) }` |
| Route-model binding | `let found = Book->find(id)` then `?? throw NotFound` in each handler | `Route::get('/books/{book}', …)` and `show(Book $book)` | `fn show(ctx: routes.Context, book: Book)` with `get("/books/:book", show)` |
| Route policy | `->use(fn(ctx) => …)` without the model | `->can('update', 'book')` | `->can(canEdit)` with `fn canEdit(ctx: routes.Context, book: Book): bool` |
| Handler authorisation | `if not … => return ctx->forbidden()` | `$this->authorize('update', $book)` | `policy.authorize(canEdit(ctx, book))` → `Forbidden` → bare 403 through F9 |

### F14 · Live components

Livewire keeps public properties in a signed client snapshot, maps `wire:click` to public methods and re-renders. Native `kscript/live` already keeps state on the server, checks CSRF, origin and revisions, and needs no JavaScript. What hurt was the request lifecycle around it.

| Option | Spelling | Compiler | Tradeoff |
| --- | --- | --- | --- |
| **A · action selection block (recommended)** | `live(request, component:, token:, revision:) { on("increment") { … } on("rename", rename) }` | None. Reuses `matches`, `handle`, `finish`, `fail`, `context`, `param` and `reject` | One handler per action, typed inputs through F4, failures through F9. Actions are strings (`on("increment")`), checked at run time against the component's declared actions |
| B · component declaration block | `component Counter { count: int = 0 \n fn increment() => … \n fn view(): string => … }` | Open method sets (any `fn` becomes an action), `Self`-typed method parameters (F7 state) | Closest to Livewire. Needs a contract change for methods whose names the library does not know. Revisit once A shows which actions apps write |
| C · signed client snapshot (Livewire literally) | State round-trips in a hidden field with an HMAC | None, but `kscript/crypto` and a secret key | Stateless server, but a new secret, replay window and tamper surface. Contradicts the [live](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-live) rule that state stays on the server |
| D · keep helpers | `live.open(...)` and four calls | None | No gain |

**Prototype (A), `kscript/live` 0.1.0-rc.7.**

```kscript fragment
fn rename(input: live.Input, label: Label): live.Component {
    let row: Counter = input.state
    return ui(store.rename(row, label))
}

fn counter(ctx: routes.Context, id: CounterId): web.Response {
    let row = store.load(session(ctx), id) ?? throw NotFound "No counter"
    return live(ctx.request, component: ui(row), token: session(ctx).token, revision: row.revision) {
        on("increment") { return ui(store.bump(row)) }
        on("rename", rename)
    }
}
```

| Rule | Detail |
| --- | --- |
| Lifecycle | `block` runs `live.open` once: route status, POST only, `Sec-Fetch-Site`, CSRF token, revision and the action's own bindings. A rejected POST answers its status before any handler runs |
| Handler | Writes and returns the fresh `live.Component`. With a revision, the reply renders `revision + 1`. A concurrent writer then makes that form stale (409), never silently lost |
| Inputs | A named handler's parameters after `live.Input` read the validated field of that action through F4 (`label: Label`). Undeclared fields were already rejected |
| Failures | `fail`: NotFound 404, Validation 422, Forbidden 403, Conflict 409, anything else 500. No message text. A declared action without an `on` handler answers 500 |
| Review notes | Every reply renders `revision + 1`, so a handler that does not write leaves the next submit stale (409 until reload). Duplicate `on("x")` arms are accepted and the first wins |
| Not yet | Rendering a fresh frame needs `components: true`, which routes' `handle` does not pass yet. Action names are strings, not checked at compile time (option B or an F12-style index would fix it) |

### F15 · Routes after F3–F12

| Pain left | Laravel | Options | Recommendation |
| --- | --- | --- | --- |
| Load-or-404 in every handler | Implicit model binding | **A** typed model parameter bound by a model-library hook. B a `->bind(book: Book)` modifier. C keep `find` | **A, prototyped.** Reuses F4 and F7, no new syntax |
| Seven CRUD lines per resource | `Route::resource('books', BookController::class)` | **A** `resource("/books", books, key: "book")`. The library lists `export const resourceChildren: string` as data (`index get, create get /create, store post, show get /:key, …`) and the compiler adds one child per action the module exports, with `books.show` as the handler | **A, prototyped.** No library code runs at compile time. Literal path only. The key is the keyed handlers' parameter (`show(ctx, book: Book)` → `:book`), or `key:`, and every keyed handler with parameters must declare it, so a guard and the handler read the same path segment. Modifiers such as `->can` copy to every route, including keyless `index`/`store`/`create`, so a guard taking the key (`owns(ctx, book)`) is `KS_ROUTE_PARAM` on a resource; guard keyed routes by hand or use a guard without parameters. `->name` is refused, so name a route separately. Missing actions are not routed (405 with `Allow`, or 404). **Security review (independent, executed):** fixed a Medium issue where a guard on `:id` and a handler parameter `book` from `?book=` bound different records (now `KS_SIGNATURE`); also fixed a duplicate `key:`, malformed tables and substring `:key` replacement. Documented: the first matching route wins, so a resource can shadow a later explicit route. The same mismatch on hand-written routes is closed by the guarded-handler rule in F16 |
| Controller grouping | Controller classes | A module per resource, imported as an alias, is the controller. `books.show` already works as a handler reference | No change needed |
| Named-route redirects | `redirect()->route('books.show', $book)` | **A** `ctx->redirect(bookPage, id: 7)`, 303 by default, `status:` for 302/307/308 | **A, prototyped.** F12 label lowering now also applies to a `self` method whose first parameter after `self` is the route-name enum. `kscript/http` 0.2.1-rc.7 writes `Location` only for a redirect status and only for a same-origin path. The compiler pins that adapter as a (status, source) digest pair. `web.Response` gains an optional `location?: string`, and `ctx->redirect` returns `web.Response`. **Reversal (17 December, user decision A).** A separate `web.Redirect` type was proposed so that existing `web.Response` literals would not break. It is dropped: under F3's one-hook rule a handler's returns select one hook by static type, so a `store` handler that redirects on success and returns `ctx->unprocessable(err)` on invalid input would be `KS_TYPE`. Optional interface fields (`name?: T`) keep existing literals valid instead. Regression: the `/store` route in the routes `responses` fixture. **Open-redirect review (independent, executed, about 40 raw-socket probes):** no request or application value leaves the origin and header injection is not possible. Fixed: `/..//host` and `/.//host` passed (empty and dot segments now refused), and an over-long target gave an empty reply (now a `RouteContract` 500). Documented: a path parameter named `status` must go through `values:`, and `%2F` stays encoded. Not run: Windows, Linux |

**Prototype (A).** A handler or guard parameter whose type is a [block-declared model](language.md#block-declared-types) binds through the model library:

```kscript fragment
import "kscript/orm" as model
model Book(table: "books") { id: int, owner: string, title: Title }

fn show(ctx: routes.Context, book: Book): web.Response => ctx->json(json.encode(book))
routes { get("/books/:book", show) }
```

| Rule | Detail |
| --- | --- |
| Hook | `bind(self: S, key: string): Self?` on the model's library. The compiler emits `Book->bind(text)` where it would parse text (F4). `kscript/orm` 0.1.0-rc.6 parses the key by its column kind and calls `find` |
| Missing | `null` rejects like invalid text: 404 for a path segment, 422 for query input. The handler never runs. A nullable `book: Book?` receives `null` only when the input is absent |
| Shape | The bound record is checked against `Book` at that boundary (`Refine`). A malformed record is fatal `KS_TYPE`, never a half-typed value |
| Store failure | In a handler, `bind` throws `Unavailable` inside the F9 guard → bare 500. In a guard, a throwing `bind` or a malformed record closes the connection with no reply, as any throwing guard does (F5). Nothing leaks |
| Reach | The model's module, or an import of it that exports the model (`export model Book`). The module holding the routes block must also import the model library. Otherwise `KS_TYPE` at the handler reference |
| Diagnostics | No `bind` export: `KS_TYPE`. Wrong `bind` result: `KS_SIGNATURE`. Both at the handler reference. The check looks for `bind` on any import, so a `bind` only on another library reports `KS_METHOD` instead (follow-up) |
| Shape check | Extra fields pass the record check. `kscript/orm` selects declared columns only |
| Side fix | A model factory call inside a function (`Book->…` in a handler) now keeps its model tag, so F8 `Self` forms work there too |

### F14 B · Component blocks (phases 2 and 3a)

**Decided 17 December (user); phases 2 and 3a prototyped, `host` builds only.** State fields, members and a checked `html` view, with no `ctx`. Dispatch, rendering and the live lowering are not built (see Not yet).

```text
import "kscript/live" as component

component Counter {
    count: int = 0
    label: string

    fn increment() => {count: count + 1}
    fn rename(label: string) => {label: label}
}

let next = Counter.increment(row)        // Counter, count + 1
```

| Rule | Detail |
| --- | --- |
| Library | Exports a typed `field` hook (F7) and `member(self: S, name: string): S`. It sees field descriptors and member **names**, never the functions |
| State | The fields are the record `Counter` (F7, plain typed fields, so a blueprint can replace the block later) |
| Member | `fn name(inputs…)`. Every field is a local, and `this` is the current state. A parameter with a field's name shadows that field |
| Return | **Only the fields it changes**, as a record literal. The compiler merges it into the state: `Counter.increment(state, …): Counter`. An empty `{}` changes nothing |
| Checks | An unknown key in a returned literal (also in a nested `if`) is `KS_FIELD`. A value of the wrong type is `KS_TYPE`. An unknown local is `KS_NAME` |
| Call | `Counter.increment(state)` calls the lifted function (also `Book.update(ctx, book)` for a policy). A wrong arity is `KS_ARGUMENT` |
| Actions | `Counter.Action` is an enum with one member per `fn`. A typo is `KS_ENUM` |
| Names | A member name must be lower camelCase and not `Patch` or `Action` (`KS_DUPLICATE`) |
| Literals only | The `KS_FIELD` check reads returned record literals. A patch built elsewhere is still merged field by field, so an extra key never reaches the state |
| Null | A patch that **names** a key wins, even `{note: null}` for a `T?` field. A key it leaves out keeps the old value. `{count: null}` for a required field fails closed at run time (`KS_TYPE`) |
| `html` view | A fenced ```` ```html ```` child of the block. Every `{field}` must be a field (`KS_NAME`), every `on={method}` a method, and the unsafe sites in the table below are `KS_VIEW`, all with the span of the reference in the file. The library receives `view(self, source: string, refs: list)`: the markup as data and one map per reference (`name`, `path`, `start`, `end` relative to the source, `kind` text, attribute or handler, `attribute`). It decides how to render and escape |
| Not yet | Dispatching a posted action to a member with typed inputs, rendering, the lowering to the F14 A `live(...) { on(...) }` arms, the `kscript/live` library side (a library has one `block` hook, so components need their own package) and editor completion. Open questions are with the parent session |

**View reference checker.** `src/views.rs` checks the references of a fenced html view. The component view and a `view Name(...) { … }` declaration share it: `views::check(source, base, slots, handlers)` returns every `{name}` or `{name.field}` in order with a byte span, or the first rejection.

| Written | Result |
| --- | --- |
| `{name}` in text or a quoted attribute | A slot. An unknown name is `KS_NAME` |
| `on={method}` | A declared method. Elsewhere a method is `KS_VIEW`, and a slot in `on=` is `KS_VIEW` |
| `\{` | A literal brace |
| `<style>`, `<script>` (also `<script/>`), comments (`-->` or `--!>`) | Not scanned. `<textarea>` and `<title>` take slots but no markup. The attribute scanner follows the HTML tokenizer: spaces around `=`, quotes open only after `=`, any case |
| A slot in any attribute except `class`, `id`, `title`, `alt`, `value`, `placeholder`, `name`, `for`, `lang`, `dir`, `role`, `aria-*`, `data-*`, or in an unquoted value other than `on=` (so URL, style, event, `srcdoc`, `poster`, `ping` and meta sinks never take a slot) | `KS_VIEW` |
| `{count`, `{count + 1}` | `KS_VIEW` (a half-written reference). A `{` with no name after it is literal |

The checker reads names and spans only. The html library escapes each slot for its context.

### F16 B · Policy blocks

**Decided 17 December (user); phase 1 prototyped.** The block is naming and resolution on top of the F16 abilities, not a new runtime.

```text
import "kscript/policy" as policy

policy Book(strict: true) {
    fn update(ctx: routes.Context, book: Book): bool => book.owner == currentUser(ctx).id
    fn remove(ctx: routes.Context, book: Book): bool => currentUser(ctx).admin
}

routes { put("/:book", save)->can(update) }   // resolves to Book.update
```

| Rule | Detail |
| --- | --- |
| Open method set | A library that exports `member(self: S, name: string): S` takes any `fn` child. The compiler lifts each to the exported function `Book.update` (a name no source can spell) and passes the library only the name. Under F5 a library cannot call a function value, so none is passed |
| Block methods stay | A method the library also names with a `requiredX` or `optionalX` hook (such as `allowed`) is an ordinary block method, not an ability. A library can offer both styles, and `policy HasAnswer { fn allowed(request) … }` keeps working. A block with such a method is a classic block and **keeps its binding**, so do not give it the name of a model. Keep abilities and classic methods in separate blocks |
| No binding | The block names a model and binds nothing, so `policy Book` beside `model Book` is fine. An imported module may hold it (a listed `policies(...)` file) |
| `->can(update)` | Resolves in the policy of a model the **handler binds**: a handler parameter whose type is `Book` and an ability whose own `Book` parameter is the same declaration. The policy is searched in the **module itself and its listed `policies(...)` files** only. A direct import never gains a guard's name: a policy in an imported module cannot replace a local `owns` guard (security review, fixed). To use a policy from an import, name it: `->can(policies.Book.update)`. `->can(Book.update)` also guards a hand-written path whose handler binds no model: the policy's own parameters decide the binding. The policy wins over a plain function of the same name in those places. Two matching policies report `KS_ARGUMENT`: write `->can(Book.update)`. A missing name keeps `KS_ARGUMENT` |
| Same type only | A policy of another model that happens to share the name never applies: the parameter types must resolve to the same declaration |
| `strict: true` | Opt in, off by default. A route whose handler binds `Book` must carry one of its abilities (`->can(update)`, `->can(Book.update)` or `->can(policies.Book.update)`), or the compiler reports `KS_POLICY`. Strictness belongs to the **resolved model**, program-wide: a same-named model elsewhere is not affected, and a routes module that never imports the policy is still checked. A plain guard or none is refused. Group `use:` guards do not count |
| Names | `policy Book` needs a capitalised model name. A lowercase name in an imported module is `KS_MODULE_BODY` |
| Build | `host` builds only, like F17. The production CLI size is unchanged (2,091,016 bytes) |
| Not yet | Group-level abilities, editor completion of `->can(` (phase 4) |

Evidence: `tests/policy_block.rs` (VM and standalone parity, qualified and ambiguous names, duplicate ability, a library without `member`, strict, a listed policies file serving a listed routes file, an imported policy that cannot replace a local guard, strict across modules by model identity, lowercase names).

**Security review (independent, executed).** Fixed with regressions: an imported module's policy could replace a local guard function of the same name (policies now come from the module and its listed `policies(...)` files only); `strict` was keyed by model name, so a same-named model satisfied it, and it applied only where the routes module imported the policy (now keyed by resolved type, program-wide); a lowercase `policy note` in an imported module was accepted and ignored (now `KS_MODULE_BODY`). Held: lifted names cannot be spelled or called from source, no new grants (policy files stay libraries), listed policy functions are not callable from routes files, no import-time code from a block in an imported module, duplicate abilities are `KS_DUPLICATE`, the production build behaves as before. Not run: group guards, standalone builds beyond the parity test, local variables shadowing an import alias.

### F16 · Guards and policies

Laravel has Gates (closures by ability name), Policies (a class per model with `update(User, Post)`) and `can` middleware with implicit binding.

| Option | Spelling | Compiler | Tradeoff |
| --- | --- | --- | --- |
| **A · abilities are functions (recommended)** | `fn canEdit(ctx: routes.Context, book: Book): bool` then `->can(canEdit)` or `policy.authorize(canEdit(ctx, book))` | Guards bind typed parameters like handlers (F4 + F15) | Typed and checked at compile time. A missing ability is `KS_NAME`, so there is no runtime "no policy" state. Group abilities in a module per model (`books.canEdit`), which is Laravel's policy class |
| B · `policy Book { fn update(user, book) }` block | `->can(update, book)` | Open method sets plus an identity hook to supply `user` | Reads like Laravel. Needs both compiler features from F14 B. Same checks as A once built. Revisit with F14 B |
| C · string Gate registry | `gate.define("update", fn …)` and `can("update", book)` | None | Abilities become strings and function values, which a library cannot call (F5 `KS_GRANT`). Typos surface at run time. Not recommended |
| D · status quo | `->use(fn(ctx) => …)` plus loading the model again in the guard | None | Guard cannot see the bound model |

**Prototype (A).**

```kscript fragment
import "kscript/policy" as policy

fn canEdit(ctx: routes.Context, book: Book): bool => book.owner == currentUser(ctx).id
fn canRemove(ctx: routes.Context, book: Book): bool => currentUser(ctx).admin

routes {
    group("/books", use: signedIn) {
        get("/:book", show)
        put("/:book", update)->can(canEdit)
        delete("/:book", remove)
    }
}

fn remove(ctx: routes.Context, book: Book): web.Response {
    policy.authorize(canRemove(ctx, book))
    …
}
```

| Rule | Detail |
| --- | --- |
| `->can` | `kscript/routes` 0.3.0-rc.5 exports `guardCan`, the same lazy guard as `->use` with 403 by default. The library never receives the function |
| Guard parameters | A declared guard may take typed parameters after its context: text types and F15 models. They are filled before the guard runs by **`pathParam`**, which reads path segments only. Without that hook, guard parameters are `KS_SIGNATURE`. A query value can therefore never choose what a guard authorises. Missing input calls `reject` (404 for a path segment, 422 otherwise) and neither the guard nor the handler runs. An inline `fn` guard with extra parameters fails at run time with `KS_ARGUMENT` (follow-up: compile time). **Handlers behind a keyed guard (17 December, user decision).** When any guard on a leaf takes parameters, the handler's parameters also read through `pathParam`, so a guard on `:id` and a handler reading `?book=` can't act on different records. With literal route and group paths, a handler parameter or a required guard parameter with no `:name` segment is `KS_ROUTE_PARAM`; with a computed or labelled path, the missing segment rejects at run time. ⚠️ Query options such as `page` are not handler parameters on such a route; read them through the context. Regression: `tests/guarded_params.rs`. Independent review (executed): no bypass found |
| `authorize` | `kscript/policy` 0.2.0: `authorize(allowed: bool)` throws `Forbidden "Not authorized"`. The routes and live `fail` hooks answer a bare 403. The message never reaches the client |
| Default deny | A guard must return `bool` (`KS_TYPE` otherwise, also at run time). A missing ability is a compile error (`KS_ARGUMENT` at `->can`). A throwing guard is uncaught and closes the request without a reply (F5) |
| Identity | Guards read the user from `ctx` (an authenticated session), never from a parameter. Handlers still read unnamed parameters from the query (F4) |
| Bind once | The first guard that binds a model parameter keeps the record in a hidden slot for that leaf. Later guards and the handler with the same parameter name and model reuse it, so `bind` runs once per request and the handler acts on the record the guard authorised. A name that two guards type with different models binds separately. Each leaf starts unbound. Regression: `a_guarded_route_binds_its_model_once_on_both_backends` |
| Known costs | A guard's 404 for a missing model tells an unauthorised client that the ID does not exist, as in Laravel |

**Decisions for the user**

| # | Question | Recommendation |
| --- | --- | --- |
| 1 | F14: keep A (string actions) or invest in B (`component` declaration with open method sets)? | **Decided 17 December: B**, with a fenced ```` ```html ```` view and `{method}` references (user) |
| 2 | F16: plain ability functions (A) or a `policy Book { … }` block (B)? | **Decided 17 December: B**, and `->can(update)` completes from the policy (user) |
| 3 | Resource routes and redirects: build next? | **Decided: yes.** Both prototyped |
| 4 | Bind once and share between guard and handler? | **Decided: yes.** Merged |

**Decision, 17 December (user).** "If new language features are added for simplicity and a prettier and easier way - then add them." This is the explicit change that [AGENTS.md exceptions](../AGENTS.md#exceptions) require. Where a cleaner spelling needs a language or compiler feature, build the feature rather than a library-only workaround. Each feature still covers valid and invalid inputs, spans, editor completion, a security review where it touches permissions or input parsing, and the 2,100,000-byte budget.

**Security review (independent, executed on the VM and standalone).** One high finding, fixed: guard parameters fell back to the query, so `put("/a/:id", edit)->can(canEditBook)` authorised `?book=1` while the handler changed `:id`. Guards now read the path only (`pathParam`); the regression is now a compile error (`KS_ROUTE_PARAM`) in `tests/model_binding.rs` and `PUT /by-id/2?book=1` → 422 in the routes `can` fixture. Also fixed: `kscript/orm` `bind` never bound `uuid` or `slug` keys (storage test added). Accepted and documented above: no reply when a guard's bind fails, `revision + 1` after a no-write action, duplicate `on` arms, extra record fields, `bind` resolved from any import. Checked sound: hostile keys, ordering (no bind before a match or after a denial), no message, input or token in any 403/404/422/500, live CSRF, origin and revision checks, no new grant, lock drift on a changed model library. Not run: PostgreSQL, Linux, Windows, `--fast`, the LSP.

**Size.** Production CLI (`x86_64-unknown-linux-musl`, `--no-default-features`, local rust-lld): 2,044,648 → 2,055,048 bytes (+10,400), 44,952 under the 2,100,000 budget. The libraries add no compiler code.

**Evidence.** kscript-lang: [`tests/model_binding.rs`](../tests/model_binding.rs) (VM and standalone parity, a malformed record, missing hook, wrong hook, unreachable model, guard with a list parameter, guard reject reads its state). kscript-libraries: `kscript-routes/tests/plans.py` `can` fixture (HTTP 200/403/404, no message in a 403, invalid `->can` and `authorize` cases), `tests/live-block.test.kscript` (GET, actions, typed input, stale 409, bad token, cross-site, undeclared field, authorize 403, missing handler), `tests/storage-model.test.kscript` (`bind` on SQLite with hostile keys).

### F19 · Doc comments and attributes

**Decided 17 December (user), prototyped.** Rules and the attribute table are in [language](language.md#doc-comments-and-attributes).

| Candidate | Decision | Reason |
| --- | --- | --- |
| `@example { … }` and `@example("title") { … }` | Adopt | Real code that is parsed with the module and run by `kscript test`, so docs cannot rot |
| `@deprecated(use: name)` | Adopt | Warning, quick fix and docs badge from one fact. `use:` must resolve |
| `@see(name, …)` | Adopt | A broken cross-link is an error |
| `@category("…")` | Adopt | The only navigation grouping the docs need |
| `@experimental` | Adopt | Information only, so it never fails `check` |
| `@internal` | Adopt, no `@hidden` | One spelling for exported compiler hooks such as `guardUse` |
| `@throws(Kind, …)` | Adopt | A direct `throw` is checked. Callees are not traced |
| `@since` | Reject | Computed from release history, never written |
| User-defined attributes and macros | Reject | Keeps one semantic model and a small core |

**Open.** Use-site warnings resolve qualified names, local names and arrow methods whose name only one imported module deprecates. A call spelled as a block child, or an arrow method two libraries share, is not flagged until the compiler exposes resolved callees. Examples need the declaring file next to a writable folder, because `kscript test` writes a temporary sibling.

**Size.** Production CLI (`x86_64-unknown-linux-musl`, `--no-default-features`, local rust-lld): main 2,088,904 → 2,091,304 bytes (+2,400), 8,696 under the 2,100,000 budget. The parser change is the only production code.

### F17 · Bootstrap across route files

**Prototyped (experiment). Option A chosen by the user on 17 December.** Spelling:

```kscript fragment
// app.kscript
fn apiAuth(ctx: routes.Context): bool => …

bootstrap {
    routes("routes/web.kscript")
    routes("routes/api.kscript", prefix: "/api", use: apiAuth)
    policies("app/policies.kscript")
}
```

```kscript fragment
// routes/api.kscript
import "kscript/routes" as routes

fn invoice(ctx: routes.Context): string => …

routes {
    get("/invoices/:id", invoice)->name(invoice)
}
```

| Rule | Behaviour |
| --- | --- |
| Where | A top-level `bootstrap { … }` block in the entry, without arguments and only once. `bootstrap` is not a keyword: an import named `bootstrap` keeps its meaning |
| Listing | Literal, project-relative `.kscript` paths. They resolve like `./` imports: no `..` above the project, no absolute path, no link, no missing file, no test module, no file listed twice (`KS_IMPORT_PATH`, `KS_TEST_ONLY`, `KS_DUPLICATE_IMPORT`, `KS_APP`). No globbing |
| Route files | Imports, functions, types and exactly one `routes { … }` block without arguments. Every file uses the same routes library. Importing a route file elsewhere stays `KS_MODULE_BODY` |
| Joining | The loader rewrites the block into one program `routes` block, in listed order, and moves each file's `routes { … }` children into it. Every file becomes `group(prefix, guards…) { … }`. Guard functions resolve in the entry, routes and handlers in their own file. They compose with F5 guards and F16 policies |
| Guard scope | **Decided 17 December (user): per file.** `use:` and `prefix:` cover only the routes in their own file, like a Laravel middleware group. A guard is never a promise about a URL prefix: another file can answer under it, so protect those routes in their own file. The static bypass check was dropped because it could not be made sound (`prefix: "/"`, `:param` segments and computed paths slip through). Regression: `route_files_join_one_program_block_on_both_backends` denies every route in the guarded file and none in the others |
| Names | F12 names are program-wide and include the file's prefix. A duplicate across files is `KS_DUPLICATE`. `routes.url(name)` works in every file |
| Grants | The entry and its listed `routes` files are the application, so a route file may call a library the manifest delegates (`listen`, `service`). Their imports and `policies` files stay libraries and are still checked |
| Entry | `kscript`, `run`, `serve`, `check`, `lock` and `build` without a file use `kscript.json` `main`, then `app.kscript`, `main.kscript`, `index.kscript`, `web.kscript`. Deploy keeps its entry from the environment |
| `policies` | `policies(file)` loads a declarations-only module into the program and lock. `environments(file)` was dropped: `kscript run` already discovers `environments.kscript`, so listing it added a path check and nothing else |
| Builds | Part of the `host` builds, which can serve. The production CLI (`--no-default-features`) has no `bootstrap` block because it has no `serve`, `deploy` or `--serve` command (checked 17 December): it cannot serve source at all, so production runs a standalone program built by a `host` CLI. `tests/app_bootstrap.rs` and the starter test in `tests/projects.rs` build `app.kscript` with `build` and `deploy --lock` and serve the result. `app` is an unknown block library (`KS_IMPORT`) in the production CLI. CI runs `tests/app_bootstrap.rs` in the `host` matrix and `tests/app_omitted.rs` in the default one |
| Lock | The lock lists every file as a hidden import of the entry (`#app0`, `#app1`, …) |
| Editor | Completion offers `routes()` and `policies()` in the block, and route names from every file (with the file's prefix). Definition and document links follow each path |

**Security review (independent, executed).** Fixed with regressions: a listed `.test.kscript` file ran in production (now `KS_TEST_ONLY`); an `app` block nested in a function reused the top-level listing by position (the loader now rewrites only the top-level block, so a nested one is an unknown block library); a `policies` file gained application grants (now `routes` only). Second review of the loader rewrite (executed): a policies file could import a listed routes file and borrow its application rights (now `KS_APP`: only the entry and other routes files import a listed routes file), and extra arguments on `policies(...)` were dropped silently (now `KS_APP`). Held: path containment, symlinks, `.test.kscript`, hidden aliases, per-file guard scope and name resolution. Regression: `a_policies_file_cannot_borrow_a_routes_files_rights_or_take_guards`. Closed by decision: the guard-bypass check (per-file scope above). Open: a case-variant spelling of one file loads it twice on case-insensitive file systems, as imports already do. Checked sound: path escapes, links, empty, unicode and long names, 300 listings (`KS_MODULE_LIMIT`), malformed routes files and app blocks, `environments` redirection, lock drift. Not run: Linux, Windows, a live LSP session, `--workers` above 1.

**Size.** Production CLI (`x86_64-unknown-linux-musl`, `--no-default-features`) 2,088,904 → 2,091,016 bytes (+2,112), 8,984 under the 2,100,000 budget. The loader rewrite and the grants, starter and index changes sit behind `host`. Before gating, the same code measured 2,102,248 (+13,344) after the cuts below. The budget was not raised. Reductions tried: one shared error message, no `environments(...)`, no bypass check, a lookup instead of a prefix map, one test-module check shared with imports, one `group` shape for every file. Moving instead of cloning added 3.9 KB. `panic = "abort"` would save 172 KB (1,929,576 bytes) but changes worker panic isolation, so it was measured only.

**Evidence.** [`tests/app_bootstrap.rs`](../tests/app_bootstrap.rs): VM and standalone parity, guard denial, no-file entry, lock coverage, every invalid listing with its span, bypass in both orders, duplicate names, two blocks, links, editor completion, grants for listed files but not their imports. [`tests/lsp.rs`](../tests/lsp.rs) `app_listed_paths_navigate_to_their_files`. Manually served with the catalog/106.1 libraries: `/ping` 200, guarded `/api/…` 403 without the token and 200 with it, unprefixed path 404.

### F22 · Handlers by kind

**Prototyped (experiment), `host` builds.** Decided by the user on 17 December. Rules and the parameter table are in [handlers by kind](language.md#handlers-by-kind).

| Aspect | Detail |
|---|---|
| Shape | No `ctx`. A handler declares a path name or model, a defaulted scalar (query, unguarded only), an interface (validated body), `request: Request`, or a provider type from an imported library. The return type picks the reply |
| Provider hook | `export fn provide(request): T?` in the module that declares `T`. The application calls it, so the routes core knows nothing about auth and an app that imports no provider pays nothing |
| Results | `handleX(self, value: T)` by exact type, then `handleText`, `handle`, `handleJson`. `Redirect` is a plain interface the routes library owns |
| Entry | `main.kscript` is the only default entry. `app.kscript`, `index.kscript` and `web.kscript` give `KS_ENTRY` with a rename hint. `main` in `kscript.json` still overrides |
| Not yet | `view Name(params) { … }` declarations (they reuse the `component` view checker, so they follow it), `Page<T>` (needs F20 generics) |
| Evidence | [`tests/handler_injection.rs`](../tests/handler_injection.rs): VM and standalone parity, every parameter kind, failure hooks, `KS_RENAMED` and `KS_ROUTE_PARAM` with spans. [`tests/discovery.rs`](../tests/discovery.rs): entry rule |
| Size | Production CLI (`x86_64-unknown-linux-musl`, `--no-default-features`): 2,093,768 → 2,096,264 bytes (+2,496), 3,736 under the 2,100,000 budget. The resolver sits behind `host` |

### F23 · Bootstrap and project folders

**Prototyped (experiment), `host` builds.** Decided by the user on 17 December: KScript is not tied to applications, so `app` becomes `bootstrap`.

| Aspect | Detail |
|---|---|
| Block | `bootstrap { … }` lists files. `routes(…)` and `policies(…)` keep their F17 meaning. Any other child `name("file")` is accepted when a loaded library declares the folder `name`. A project that imports no routes library has no web code in its bootstrap |
| Manifest | `kscript.json` takes a top-level `"main"` and `"paths": {"jobs": "jobs"}`. The old `"app": {"main": …}` and the `app { … }` block give `KS_RENAMED` (the block's fix replaces only the name) |
| Library hook | A library's `kscript.json` lists `"folders": ["jobs"]`. Only the project's direct dependencies count, and `routes`, `policies`, `bootstrap`, `tests`, `src` and `libraries` are reserved (`KS_MANIFEST`). The compiler never names a folder itself. `paths` moves one, and a `paths` name no imported library declares is `KS_FOLDER` |
| Loader | Compile time. Files are sorted by name, `.kscript` only, never `.test.kscript`, at most 256 per folder. Each joins as hidden import `#folder:<name>:<i>` (a listed file is `#listed:<name>:<i>`), and may hold one top-level block. Only a listed routes file may import another listed routes file, so a folder file cannot borrow its rights. A folder is read only inside the project root and symlinks are ignored. A missing default folder is fine, a missing or linked configured folder is `KS_FOLDER`. `kscript check` returns `loaded` with each folder and file |
| Security review | Independent, executed (notes folder `bootstrap-security-review.md`). Fixed with regressions: a folder file could import a listed routes file, a listed file and a folder file could share an alias, a transitive dependency could claim folders, reserved names. Also fixed: same file under two spellings loads once, and a folder read stops at 4,096 entries. Not tested: Linux and Windows file-system behaviour, a live swap race |
| Not yet | `routes` and `policies` are still known to the loader. Moving them behind the same hook needs a library-side registration form |
| Evidence | [`tests/bootstrap_folders.rs`](../tests/bootstrap_folders.rs): non-web bootstrap, ordering, `paths`, traversal and symlink refusals, renames. [`tests/app_bootstrap.rs`](../tests/app_bootstrap.rs) |

### F24 · View declarations

**Prototyped (experiment), `host` builds.** `view BookPage(book: Book) { ```html … ``` }` declares a function. It needs a view library imported as `view`: one that exports `declare(source: string, refs: list, values: map)`. The compiler names no type. The function's result is `declare`'s result type, qualified by the alias.

| Aspect | Detail |
|---|---|
| Lowering | `fn BookPage(book: Book): view.View { return view.declare(source, refs, {book: book}) }`. `export view` exports it |
| Checks | [`views::check`](../src/views.rs) with the parameters as slots and no handlers. A slot nobody declared is `KS_NAME`, a slot in a URL, style or event sink or any handler is `KS_VIEW` |
| Field paths | `{book.title}` also lowers to a field access with the reference's span, so an unknown field is `KS_FIELD` at the markup |
| Errors | Name not capitalised, a parameter that is not `name: Type`, a second fence or any other child is `KS_VIEW`. A duplicate parameter is `KS_DUPLICATE` |
| Library contract | `refs` entries: `name`, `path` (fields after the root), `start`, `end` (character offsets in `source`), `kind` (`text`, `attribute`), `attribute`. Rendering and context-aware escaping belong to the library, which must also refuse `kind` and `attribute` values the checker never produces (`kscript/view` does) |
| Refused markup | A slot inside `<svg>` or `<math>` (the parser's rules differ there), a `<!--` inside `<script>`, and a reference path over 16 segments are `KS_VIEW`. A library that also exports `block` is not a view library |
| Limits | Parameter types are a name or `alias.Name`. No `?`, generics or defaults yet |
| Evidence | [`tests/view_decl.rs`](../tests/view_decl.rs): both backends, and the compile errors with spans |

## 5. Delivery order

| Phase | Roadmap milestone | Work | Depends on | Exit evidence |
| --- | --- | --- | --- | --- |
| A | 5 · Applications | F1 lowering (prototyped), then F2 and F10 in libraries | — | Identical plans and locks. Ported `examples/run` and deploy examples |
| B | 1 · Language | F3, F4, F9 hooks and a `kscript/routes` major bump | — | `notebook`, `browser-auth` and `fullstack` on routes blocks with identical HTTP fixtures on the VM and standalone |
| C | 1 · Language | F5 lazy guards, F6 catchable boundary | F5: PR #4 merged, its `KS_GRANT` limit resolved. F6: none | Guard call counts, 422 paths, independent security review per [AGENTS.md](../AGENTS.md#security-review) |
| D | 1 · Language | F7 block-declared types, then the F8 prototype | B | Typed `model` in `kscript/orm`. F8 decision recorded in this chapter |
| E | 5 · Applications | F11, F12, F13 | D | Editor tests for hover and completion offline |
| F | 5 · Applications | F14 live block, F15 model binding, F16 `->can` and `authorize`, then resource routes and redirects | B, C, D | HTTP fixtures on the VM and standalone, independent security review |

Every compiler phase updates [language](language.md), its tests (`tests/typed_blocks.rs`, `tests/contracts.rs`), `kscript describe` and the LSP before the library release. Each phase needs a paired catalogue pin, as SCRATCHPAD requires.

### Library migration

| Package or example | Change | Phase |
| --- | --- | --- |
| `kscript-run`, `kscript-providers` | No code change for F1. F2 in `kscript/run` 0.4.0. `kscript-providers` not yet | A |
| `kscript-docker` and other command providers | Accept `Setup` from the children form | A |
| `kscript-sql`, `kscript-migration` | New `kscript/migration` package (prototyped). `kscript/sql` keeps `statement`, `query` and `migration(...)`, and gains `dialect()` | A |
| `kscript-routes` | `V = web.Response`, `handleText`, `param`, `reject`, `fail`, function guards | B, C |
| `kscript-web` | `Response` builders stay. `rule` lists are deprecated after F6 | C |
| `kscript-middleware` | Function guards pass to routes with a `failure:` status (F5). `pipeline` and `group` are deprecated | C |
| `kscript-orm` | `model` block with `field(type: FieldType)`, then F8 query verbs | D |
| `examples/fullstack`, `notebook`, `browser-auth` | Replace `router.table`, enum and `ctx.name` ladders with a routes block | B |
| `examples/route-groups` | Lazy guards replace the eager `version` gate | C |

Migrations are explicit per [delivery and migration](roadmap.md#application-migration). There is no backward-compatibility requirement, but each library keeps the old spelling for one prerelease so examples can move in separate PRs.

## F21 value rules and model constraints

**Decision, 17 December (user).** Validation flows API → model → database with no hand-written checks. F21a is approved. `pattern` (F21b) is held. Design: `side-session-notes/…/f21-design.md`.

| Piece | Status |
| --- | --- |
| `trim`, `lower`, `upper` on `type … with [string]` | ✅ implemented, VM and native, image-encoded |
| Field flags `username: Username(unique)` | ✅ implemented. Each flag is an optional `bool` member the library's `FieldType` declares (`unique?: bool`). Unknown flag `KS_ARGUMENT`, repeat `KS_DUPLICATE`, spans on the flag. The core knows no flag names |
| Rule-key completion inside `type … with […] { }` | ✅ editor, by base type |
| Rule data in `FieldType` (`rule?: list`: `[min, max, oneOf, fold, pattern, ...values]`) for `CHECK` | ✅ on `feat/value-pattern` (see Size) |
| ORM `UNIQUE`, 422 mapping with `path`, `CHECK` | libraries PR, after this one |
| `pattern: '…'` | ✅ on `feat/value-pattern` (own bounded Pike VM, differential-tested against Python `re`, 22,384 cases, 0 mismatches). Fits after `panic = "abort"` (see Size) |

**Size.** Production musl CLI (`--release --no-default-features`, `CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld`): main `93f5fc3` 2,093,736. With F21a mapping flags and field flags 2,098,888 (+5,152, 1,112 under 2,100,000). With `pattern` and rule data (`feat/value-pattern`) after `panic = "abort"`: 1,948,680 against main 1,930,504 (+18,176, local rust-lld; CI reads 4–11 KB higher), 151,320 under. `pattern` alone is +18,144 against F21a: the matcher code plus its source packed for native builds. Rule data is +2,336. 

**Errors.** A duplicate on a non-key `unique` field is 422 `{path, code: "unique"}`. A duplicate key stays 409. The storage service reports the constraint kind and column only, never SQL text.

## F20 records, composition, generics and typed ORM results

**Decision, 17 December (user): implement all.** One record keyword (`interface`), `with [A, B]` composition, generics, `is`, derived types and ORM results typed by model. Design note: `f20-design.md` in the shared notes. This change is phase 1.

| Piece | Status |
| --- | --- |
| `interface` with fields, optional fields, defaults, methods, constructor and shared `catch` | ✅ phase 1a. `type Name { }` and `class Name { }` are `KS_RENAMED` |
| `interface X with [A, B]` composition across modules, method dispatch, completion | ✅ phase 1b |
| `this` in a composed method has the composing type; composed types get a constructor | ✅ phase 1c |
| `model User(…) with [Authable]` (trait fields become columns through `field()`) | ✅ phase 1c |
| Generics, `list<T>`, `is`, derived types (`with [User] { omit }`), typed ORM verbs | ❌ later phases |

**Dispatch.** A composed method is copied once per composing type (a stamp) and compiled in the declaring module, so its names resolve there and `this` has the composing type. A method that fails with `KS_FIELD` on the bare interface (it reads a field only a composing type has) is marked self-only: callable on composing types, `KS_METHOD` on the bare interface. A caller still needs the composing type's module as itself or a direct import, and the callee's grants. Phase 1b called the declaring module's copy directly with `this` typed as the trait. The `#with` pseudo-child of a model block carries the names, like `#html`.

**Contract files.** A contract file may declare only types. The generated constructor (returns its parameters, literal defaults) is accepted. Methods are code and stay `KS_MODULE_BODY`.

**Size.** Production musl CLI (`--release --no-default-features`): base `9d9c8da` 2,093,768. Phase 1a +1,824 bytes. Phase 1b measured below in PROGRESS.md. Main moved to 2,101,128 with F21a, which is already over the 2,100,000 budget before F20.
