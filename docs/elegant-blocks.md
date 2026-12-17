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
| Migration | `model Visit(auto_create)` and `$db->create_table(Note)` | `sql.migration(1, ["CREATE TABLE ..."], ["DROP TABLE books"])` | A `sql.migration v1 { … }` block whose `up` child takes a `sql` fence, or `createTable(Book)` |
| Environment | `environment local(default) { fn build(setup: Setup) => $setup->run(as: site, reload)->provide([MySql]) }` | Same chain inside `fn build`, for example `setup->run(as: script, entry: "main.kscript")->provide([mailpit])` | `environment local(default) { run(as: site, port: 8080, reload) provide(mailpit) }` |
| Provider | `MySql(version: '9.1')`, `Docker(image: ..., read_only)` and `type Redis extends Provider` | String constants plus side maps: `provide([mailpit], images: {mailpit: pin})` | `provide(mailpit(image: pin))`, where a provider is a typed value from an exported function |
| Health check | `check(path: '/up', every: 30s)` | `check(path: "/up", every: 60)` in integer seconds | `check(path: "/up", every: 30s)` as a native duration |
| Deploy | `->deploy(to: Server(host: @env('DEPLOY_HOST')))` | A separate `environment { name: "staging", image: ..., setup: providers {...} }` registration | Open. See F13 |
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
| F3 | Handler result by static type (`handleText` / `handle`) | experiment | compiler hook | R1 |
| F4 | Typed handler parameters from a `param` hook | experiment | compiler hook | R3 |
| F5 | Lazy guards as function values | agreed dependency (row 2) + experiment | library after PR #4 | R2 |
| F6 | Catchable typed boundary for input | experiment | compiler | R6 |
| F7 | Block-declared types (`model Book { … }` declares `Book`) | experiment, prototyped | compiler | R4, R9 in part |
| F8 | Field words and record-typed named arguments for queries | experiment, prototyped (option C) | compiler | R5 |
| F9 | `fail` hook maps thrown types to a result | experiment | compiler hook | `@abort` |
| F10 | Migration blocks with `sql` fences | experiment | library | raw lists |
| F11 | Query SQL on hover | open | editor | C# `QuerySql` |
| F12 | Named routes and URL generation | open | library + editor | C# `name:` and `@route` |
| F13 | Deploy target inside the environment block | open | library + CLI | split registrations |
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

```kscript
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
| Next | Move this repository's catalogue pin to `kscript/run` 0.4.0, then switch [the managed example](../examples/run/managed/environments.kscript) to `provide(mailpit, image: ...)` |

### F3 · Handler results by static type

```kscript
routes {
    get("/ping") { return "pong" }
    get("/books/:id", show)
}

fn show(ctx: routes.Context, id: int): web.Response => ctx->json(books.find(id)->encode())
```

| Aspect | Detail |
| --- | --- |
| Grammar | No change. A new optional hook `handleText(self: S, value: string): R` sits beside `handle(self: S, value: V): R`. The compiler picks the hook from each handler's static result type. The choice is one static branch per handler |
| Maps onto | The existing [selection protocol](language.md#blocks-with-children): `matches`, `handle` and `finish`. `kscript/routes` sets `V = web.Response` |
| Editor | Hover on a handler shows the hook it binds to. A mismatch reports `KS_TYPE` at the handler's result, as today |
| Security | Unchanged. `handle` still owns the response write. Cookies flow through `web.Response`, never through raw headers |
| Experiment | Compiler branch plus a `kscript/routes` prerelease. Port `notebook` from the router table to a routes block |
| Acceptance | The `notebook` HTTP fixtures return the same statuses, bodies, content types and `Allow` headers on the VM and standalone. [Conciseness](conciseness.md) ratio does not rise. A handler returning `int` reports `KS_TYPE` |

### F4 · Typed handler parameters

```kscript
fn show(ctx: routes.Context, id: int): web.Response { … }
fn tagged(ctx: routes.Context, tag: slug, page: int = 1): web.Response { … }
```

| Aspect | Detail |
| --- | --- |
| Grammar | No change. A new optional hook `param(self: S, name: string): string?`. After `ctx`, each handler parameter is filled by `param(name)` and converted with the existing [native type](native-types.md) parsing |
| Failure | A missing or invalid value calls a hook `reject(self: S, name: string): R`. Routes answers 404 for a path parameter and 422 for input. The handler never runs |
| Editor | Completion offers parameter names that occur in the path literal. A handler parameter absent from every path that uses it warns (`KS_ROUTE_PARAM`, proposed) |
| Security | Conversion uses the same checks and limits as typed boundaries. A refinement such as `slug` rejects traversal before the handler runs |
| Experiment | Compiler branch. Route `fullstack` `/api/books/:id` through a routes block |
| Acceptance | `/api/books/7` binds `7`. `/api/books/x` answers 404 without running the handler. `/api/books/99999999999999999999` answers 404 rather than `KS_OVERFLOW` |

### F5 · Lazy guards

```kscript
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
| Status | Function values are **agreed** (contradiction row 2, implemented in PR #4, open). Passing them to `group` and `modifyUse` is the experiment |
| Maps onto | `group(self: Scope, prefix: string, use: fn(Context): bool)` and `modifyUse`. A guard runs only for a matching route, so `/health` never opens the identity store |
| Editor | Signature help shows the function type. Passing a `bool` reports `KS_ARGUMENT` with a quick fix that wraps it in `fn(ctx) =>` |
| Security | PR #4 records a known limit: a generic library `apply(f)` fails to lock with `KS_GRANT` once the app creates a function value that uses a granted library. Guards calling `kscript/auth` hit this. Resolve it before the library ships, without widening grants |
| Acceptance | A rejected guard answers its failure status and skips the handler. An unmatched path never calls the guard (count calls in a fixture). A guard calling an ungranted adapter fails at lock time |

### F6 · Catchable typed boundary

```kscript
interface NewBook { title: Title, pages: Pages }

fn create(ctx: routes.Context, form: NewBook): web.Response { … }
let book: NewBook = ctx->fields() catch Type as err => return ctx->invalid(err)
```

| Aspect | Detail |
| --- | --- |
| Grammar | No change. A typed `let` with an attached `catch` makes the boundary failure catchable as `Type`. Without a `catch` it stays fatal, so existing programs behave as before |
| Detail | `err` gains `path` (such as `pages`) and `expected`. Routes uses them for a 422 body |
| Maps onto | The [typed boundary](language.md#public-library-types) checks that already run on the VM and standalone. F4 uses the same path for a record parameter such as `form: NewBook` |
| Editor | Hover on `form` shows the interface. Field completion works on the typed value, unlike `input.values` |
| Security | Same limits (depth 48, value limits). Extra fields are kept today. Decide whether input binding drops them (**open**) |
| Acceptance | Valid input yields a typed value. A missing field, a refinement breach and a wrong type each produce `err.path`. Without `catch`, the same input still fails with fatal `KS_TYPE` |

### F7 · Block-declared types

**Prototyped (experiment).** See [block-declared types](language.md#block-declared-types).

```kscript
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
| Editor | Type completion, hover and go-to-definition use the same lowering. Definition points at the name in the block header. `kscript describe` lists both types |
| Security | The descriptor is data built from type names and checked literals. The library never sees source or executes field types. Defaults reuse the exported-constant check, so calls, interpolation and collections are refused. Locks, grants and host access are unchanged |
| Limits | Records require every field, as other interfaces do. The default is library data, not a record default. `models.Book.Field.title` is not an expression yet. Lowercase or function-local blocks declare no type |
| Evidence | [Block tests](../tests/typed_blocks.rs) and [contract tests](../tests/contracts.rs) on the VM and standalone. The [LSP test](../tests/lsp.rs) covers hover and definition. `kscript/orm` gains the block in kscript-libraries (paired draft PR) |
| Acceptance | `let b: Book = {...}` is checked statically and at dynamic boundaries (`KS_FIELD`). `Book.Field.title` exists. A field type that is not a type reports `KS_TYPE` at the field. A duplicate field still fails with `KS_DUPLICATE` |
| Next | F8 uses `Book.Field` for column words. F10 `createTable(Book)` can read the descriptors, including defaults |

### F8 · Field words and record-typed named arguments

```kscript
let recent = Book->where(owner: owner)->sortBy(id, descending)->take(10)->rows()
Book->where(id: id)->update(days: plan)
```

**Decided 17 December: option C** (user choice), with `.field` words, list verbs and `rows()`. Status is now experiment. The library needs a parameter whose type depends on the receiver. `where` takes the receiving model's fields as named arguments. `sortBy` takes one of its field words.

#### What C# did

C# declared query methods with four receiver-bound type forms. They were metadata strings that the analyser read, not general generics ([`SelfType.cs`](https://github.com/orimovo/kscript/blob/master/KScript.Syntax/Metadata/SelfType.cs), [`DataColumns.cs`](https://github.com/orimovo/kscript/blob/master/KScript.Language/Analysis/DataColumns.cs)).

| C# form | Meaning | Example |
| --- | --- | --- |
| `Self` / `Self?` / `Self[]` | The receiver's record type | `->find(id): Self?`, `->get(): Self[]` |
| `column: Self.fields` | One field name, written bare | `->order_by(total: desc)`, `->sum(total)` |
| `values...: Self` | Field names and values, each checked against its field | `->where(status: 'paid')` gives `KS5012` for `total: 'lots'` |
| `Self[column]` | The type of the field that `column` names | `Order->value(total)` is a `number` |

It also turned lambdas into SQL (`->where(fn(o) => $o.total > $big)`). Values became parameters. Unsupported parts were a `Query` error.

#### Mechanisms

| Option | Library signature | Gain | Cost |
| --- | --- | --- | --- |
| **A** · light generics | `fn where(self: Query<M>, ...match: partial M): Query<M>` | General. Other libraries (cache, search, forms) reuse it | User-visible generics, `partial`, rest parameters and inference in every chain. The largest type-system change. Editor and diagnostics must explain `M` |
| **B** · per-model specialisation | Unchanged `self: Query`. The compiler clones each verb per model | No new syntax for library authors | Binary grows with models × verbs against the 2,000,000-byte budget. The library still needs some placeholder to say *which* parameter is typed by fields. Diagnostics point at clones |
| **C** · receiver-bound `Self` forms (C# port) | `fn where(self: Query, values: Self): Query`, `fn sortBy(self: Query, column: Self.Field, descending?: bool)`, `fn rows(self: Query): Self[]` | Proven in C#. A closed set of forms, not generics. One compiled function per verb. The chain stays statically readable for F11 | A query value carries a static model tag that flows through `self` → `Query` returns. Four forms to add. Only `self`-first exports may use them |

With C the compiler binds `Self` to the F7 model that started the chain (`Book` in `Book->where`). At run time the library receives ordinary data: `values` is a map of checked values and `column` is a `Book.Field` member. No library code runs in the editor.

#### Sub-decisions

| Question | Options | Recommendation |
| --- | --- | --- |
| Field word spelling | Bare `sortBy(id)` as a [contextual enum member](language.md#contextual-enum-members) or the list shorthand `sortBy(.id)` | **`.id`**. A local binding wins over a bare enum word, so `sortBy(id)` silently means the local `id` beside `where(id: id)`. `.id` also matches list pipelines (`users->sortBy(.createdAt, descending)`). The compiler reads it as a field word when the parameter is `Self.Field` and never runs it |
| Verbs | List verbs (`sortBy`, `take`, `skip`, `first`, `count`) or C# names (`order_by`, `limit`, `offset`, `get`) | **List verbs**, as the plan states. They already exist on lists |
| Terminal | `rows()`, `get()`, `all()` or implicit | **`rows()`**. A query stays a value until read, as in C# |
| Comparisons | Named-argument equality only, or lambda-to-SQL (`->where(.pages > 100)`) | **Equality, lists (`in`) and `null` first.** Lambda-to-SQL is a later experiment. It needs a compiler-owned expression subset and its own security review |

#### Decision

**C, with `.field` words, list verbs and `rows()`.** It gives the C# reading with the least new language. It needs no user-visible generics and adds no per-model code. Revisit A only if a second library needs receiver-typed parameters that `Self` cannot express.

**Prototyped (experiment)** on top of a snapshot of F7. Commands and gaps follow.

| Aspect | Prototype |
| --- | --- |
| Library forms | `values: Self` collects the named arguments that are model fields into one map. There is no rest syntax, because `match` is a keyword and a collector needs no new grammar. `column: Self.Field` takes a field word. Results are `Self`, `Self?` or `Self[]`, which is `list` until R9. Only exports whose first parameter is `self` may use them. A default on a `Self` parameter is `KS_DEFAULT` |
| Binding | `Self` binds to the model whose block value starts the chain. The model survives verbs that return an interface of the same library (`Query`) and `let q = …` bindings. Inside the library body, `Self` is `map` and `Self.Field` is `string` |
| Values | Each field is checked against its declared type. `null` is always allowed for `IS NULL`. Lists (`IN`) are not supported yet |
| Field words | `.id` or a bare `id`. A local binding wins over the bare word, and its type must then match the enum |
| Diagnostics | A wrong value is `KS_TYPE` at the value. An unknown field is `KS_LABEL`. An unknown `.word` is `KS_ENUM`. Fields split by the verb's own parameters are `KS_ARGUMENT`. A receiver without a model rejects field labels with `KS_LABEL` |
| Security | Values are always data. A column reaching the library is a member of the model's `Field` enum. The library never sees source code. Grants and locks are unchanged. Raw `sql.query` remains for reviewed statements. An independent review executed nine cases on the VM and standalone. Fixed with regressions: extra keys through an explicit `values:` (now `KS_ARGUMENT`), a stale model after `var` reassignment, a function-local block taking the top-level model's name, a field named like a verb parameter (`KS_ARGUMENT`), duplicate field labels (`KS_DUPLICATE`), a library type named `Self`. Known and kept: `Self` and `Self[]` results are unchecked data until R9, and a `Self` collector inside a choice group is `KS_MISSING`. Not run: fast build, Windows, the LSP path |
| Size | Production musl CLI (`--release --no-default-features`, x86_64 musl, rust-lld). Main `7001f80`: 1,989,448 bytes. `feat/f7-block-types` `0bf1953`: 2,004,328 (+14,880). Plus F8: 2,013,832 (F8 +9,504, of which `.text` +7,760). F7 and F8 together exceed the 2,000,000 budget by 13,832 bytes. Reclaiming needs work outside these features |
| Evidence | [`tests/queries.rs`](../tests/queries.rs) runs valid chains on the VM and a standalone build, and checks the codes and spans above |
| Gaps | A declared function cannot read the model value yet, because F7 lowers the block to a script `let`. Handlers therefore cannot query. Also missing: exported models, editor completion for `where(▏` and `.▏`, lists and comparisons, `kscript/orm` verbs and the `fullstack` port |

### F9 · `fail` hook

| Aspect | Detail |
| --- | --- |
| Grammar | Optional hook `fail(self: S, err: Failure): R`. A catchable failure thrown by a handler goes to `fail` instead of stopping the program |
| Routes | `NotFound` → 404, `Validation` → 422, `Forbidden` → 403. Anything else → 500 with no message body |
| Security | The response body never echoes `err.message` by default. Fatal codes such as `KS_GRANT` stay fatal |
| Acceptance | `?? throw NotFound` answers 404. An uncaught `KS_DIV_ZERO` still stops the worker, as [fatal failures](language.md#fatal-failures) require |

### F10 to F13

| ID | Sketch | Status and decision needed |
| --- | --- | --- |
| F10 | `sql.migration v1 { up(…) down("DROP TABLE books") }`, where `up` takes a `sql` fence, plus a `createTable(Book)` child after F7 | Experiment, library only. Acceptance: `migrate`, `verify` and `rollback` results match the list form |
| F11 | Hover shows `SELECT … WHERE owner = ?` for a query chain | Open. The editor must not run library code. Either the library exports a declarative SQL template or the compiler owns a query IR. Decide after F8 |
| F12 | `get("/books/:id", show)->name(bookPage)` and `routes.url(bookPage, id: 7)` | Open. Needs a project-wide route index that the editor can read offline. C# had `@route` completion |
| F13 | `deploy(to: docker(image: worker()))` as a child of `environment` | Open. Today command providers register separate top-level blocks. Decide whether one block may carry both run and deploy, and how the command lock covers it |

## 4. Delivery order

| Phase | Roadmap milestone | Work | Depends on | Exit evidence |
| --- | --- | --- | --- | --- |
| A | 5 · Applications | F1 lowering (prototyped), then F2 and F10 in libraries | — | Identical plans and locks. Ported `examples/run` and deploy examples |
| B | 1 · Language | F3, F4, F9 hooks and a `kscript/routes` major bump | — | `notebook`, `browser-auth` and `fullstack` on routes blocks with identical HTTP fixtures on the VM and standalone |
| C | 1 · Language | F5 lazy guards, F6 catchable boundary | PR #4 merged, its `KS_GRANT` limit resolved | Guard call counts, 422 paths, independent security review per [AGENTS.md](../AGENTS.md#security-review) |
| D | 1 · Language | F7 block-declared types, then the F8 prototype | B | Typed `model` in `kscript/orm`. F8 decision recorded in this chapter |
| E | 5 · Applications | F11, F12, F13 | D | Editor tests for hover and completion offline |

Every compiler phase updates [language](language.md), its tests (`tests/typed_blocks.rs`, `tests/contracts.rs`), `kscript describe` and the LSP before the library release. Each phase needs a paired catalogue pin, as SCRATCHPAD requires.

### Library migration

| Package or example | Change | Phase |
| --- | --- | --- |
| `kscript-run`, `kscript-providers` | No code change for F1. F2 in `kscript/run` 0.4.0. `kscript-providers` not yet | A |
| `kscript-docker` and other command providers | Accept `Setup` from the children form | A |
| `kscript-sql` | Migration block. `statement` and `query` stay | A |
| `kscript-routes` | `V = web.Response`, `handleText`, `param`, `reject`, `fail`, function guards | B, C |
| `kscript-web` | `Response` builders stay. `rule` lists are deprecated after F6 | C |
| `kscript-middleware` | `Guard` becomes `fn(Context): bool` plus a failure status. `pipeline` and `group` are deprecated | C |
| `kscript-orm` | `model` block with `field(type: FieldType)`, then F8 query verbs | D |
| `examples/fullstack`, `notebook`, `browser-auth` | Replace `router.table`, enum and `ctx.name` ladders with a routes block | B |
| `examples/route-groups` | Lazy guards replace the eager `version` gate | C |

Migrations are explicit per [delivery and migration](roadmap.md#application-migration). There is no backward-compatibility requirement, but each library keeps the old spelling for one prerelease so examples can move in separate PRs.
