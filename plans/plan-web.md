# Typed pages and reactive actions

Milestone 5, applications. A developer should be able to return a page from a route, compose it from typed partials and add a server action without writing a second client application. Acceptance starts with closing issue 7 using an ordinary form. Enabling JavaScript should preserve the same permissions, validation and database result.

## Starting point

[Typed views](../docs/language.md#typed-views) already lower to sealed `view.Html`, with expressions, branches, loops and a layout. The host component experiment in [src/modules.rs](../src/modules.rs) instead generates a data view and a dispatcher returning the rendered state. Every member is eligible. A rendered result cannot tell a repository which state to persist.

In `kscript-libraries` on `origin/main`, `libraries/kscript-view/src/index.kscript` exports both `declare` and sealed `Html`. Separately, `libraries/kscript-live/src/index.kscript` provides server-defined components, form bindings and the `open → saved → refresh → reply` lifecycle. Its scoped snapshots already carry revisions. Reuse those checks. Neither a method name in markup nor an incoming action string grants permission.

## Proposed author experience

These sketches show the target API. The action declaration, generated controls and component rendering adapter are proposals. Application imports and repository wiring are omitted.

````text
struct Issue { id: int, title: string, closed: bool }

view Site(title: string, content: view.Html, tools: view.Html? = null) {
    <header>{title}{tools}</header>
    <main>{content}</main>
}

view IssuePage(issue: Issue, card: view.Html) {
    <k:layout Site(title: issue.title) />
    <h1>{issue.title}</h1>
    {card}
}

component IssueCard {
    issue: Issue

    action close() {
        return {issue: Issue(id: issue.id, title: issue.title, closed: true)}
    }

    ```html
    <article data-key="issue-{issue.id}">
        <k:if issue.closed>
            <p role="status">Closed</p>
        <k:else />
            <button on:click={close}>Close issue</button>
        </k:if>
    </article>
    ```
}
````

Use ordinary view calls for partials. The layout receives its body as `content`. Named slots are just parameters, for example `Site(title: issue.title, content: card, tools: IssueLinks(issue))`. Absent optional slots emit nothing. Diagnose unknown, repeated, missing or mistyped arguments at the call, including an explicit `content` competing with a layout body. Only sealed HTML belongs in an HTML slot. Escape the title as text, quote and escape attribute values, and apply URL checks in URL contexts. Never convert a submitted string to trusted markup.

```text
let routes = router.group(/issues, [
    router.get(/:id<int>, [signedIn, show]),
    router.post(/:id<int>/close, [signedIn, closeIssue])
])

// Within the authorised show handler
let card = live.renderCard(IssueCard.view({issue: issue}), controls: controls)
return IssuePage(issue, card: card)

// Within closeIssue after live.open accepts the scoped submission
let next = IssueCard.apply({issue: issue}, IssueCard.Action.close, {})
let write = issues->saveClosed(session, id: issue.id,
    expected: revision, closed: next.issue.closed)
```

The handler maps a fixed route to one enum case. The component describes a transition. The repository owns the write. The response always comes from a fresh read after a successful write.

### Extend the same model to forms

Proposed follow-up after the close action works. Keep the member grammar shared with ordinary methods. A computed value is a pure derived read, excluded from storage, input binding and the remote action set. Recompute it when a dependency changes. Validate a typed argument on the server regardless of client feedback.

```text
type Title with [string] { trim, min: 1, max: 120 }

component RenameIssue {
    issue: Issue
    computed caption(): string => "Rename {issue.title}"
    action rename(title: Title) {
        return {issue: Issue(id: issue.id, title: title, closed: issue.closed)}
    }
    <form on:submit={rename}>
        <label>{caption()} <input name="title" bind={title} /></label>
        <button type="submit">Save</button>
    </form>
}
```

Here `bind` resolves to the enclosing action's input, never a writable path into the persistent model. Add a diagnostic for an absent, duplicate or unrelated binding. Render a normal named input and native submit button. Enhance only the local draft until submit. Expose an opt-in read-only validation request for debounced previews and associate returned errors with the input. A blank title produces 422 with no mutation. Reject recursive computed dependencies and side effects. Add the unfenced component form only after the fenced version passes the same checks.

## Typed route literals

Routes are unquoted literals with typed segments. There are no string paths or string handler names.

```text
get(/users/:user<int>, [signedIn, show])

fn show(user: int) => UserPage(user)
fn signup(form: Signup): Signup => form
```

A segment type comes from the literal and must match the handler parameter. A `struct` parameter is the request body. The last item in the list is the handler and the earlier items are guards. Route functions are declared by libraries with typed generics, used for checking only. A route with no guard is public and no build or release check changes that. Named errors choose the status.

**Accept** when a mistyped segment fails at the literal, `/users/abc` never reaches the handler, and completion, rename and go-to-definition work inside the literal.

## Guards on any function

```text
fn toggle(me: auth.User, todo: Todo)->can(update) { ... }
get(/todos/:todo<int>, edit)->can(update)
```

A policy returns `bool`. A refusal is 403 and skips the body. The person checked is a named parameter. The guard holds for every caller, not only routes.

**Accept** when a direct call, a route and a component action all refuse the same user, and a refused call has no effects.

## Library add-ons

Approved by the owner on 21 December 2026. An add-on is an ordinary KScript body in a library. `next()` runs the wrapped function.

```text
export modifier retry<T>(times: int = 3) on fn(..): T {
    for i in 0..times { try { return next() } catch { } }
    return next()
}
fn rates(): Rates->can(member)->retry(5)->cache(5m) { ... }
```

| Topic | Rule | Status |
| --- | --- | --- |
| Body | Must return `T`. A `modifier` without a body only declares | Built (18b) |
| `next()` | Runs the function with the caller's original arguments. Takes none and is not a value: storing, passing or returning it is `KS_ADDON_NEXT` | Built (18b) |
| Target | `on fn(..): T` means any parameters. Exact forms keep working. A wrong one fails at the `->` | Built (18a, 18b) |
| Order | As written, left is outermost. Every `->can` runs first on every call, and a refusal touches no add-on | Built (18b) |
| Failures | `Forbidden` and fatal failures pass through `next()`. An add-on cannot catch them | Built (18b) |
| Grants | The add-on's body runs with its library's grants, the wrapped body with its own package's. Neither borrows. A new host operation is lock drift | Built (18b) |
| Lowering | Fixed at compile time with no function value. The VM, images and native builds match | Built (18b) |
| Arguments | An add-on declares a parameter list of `int`, `float`, `bool`, `string` or `duration`. Each argument at the `->` is a literal or a file constant, checked while compiling, otherwise `KS_ADDON_ARGUMENT` | Built (18c) |
| `call.key` | A hash of the function's identity and every argument, so two callers with different arguments never share an entry | Built (18d) |
| `slot` | A bounded in-process store, private to each (add-on, function) pair. A value is decoded as `T` when read, so a stale or wrong one is a miss, never trusted. Its only key is `call.key`, and a function that reads the request or runs a guard further in cannot be kept ([rules](../docs/language.md#keep-a-result)) | Built (18d) |
| Listings | Editor and offline discovery list only the add-ons that fit ([rules](../docs/language.md#add-ons)) | Built (18e) |

Out of scope until decided: add-ons on methods and `->alias.name()`.

**Accept** when a wrong target or signature fails checking, a refused call runs no add-on, neither side gains a grant, every backend prints the same, and editor and offline discovery list only the add-ons that fit.

## Views, live views and assets

| Form | Use | Status |
| --- | --- | --- |
| `view Name(args) { markup }` | A dedicated view file, no fence | Built, unreleased |
| `fn name(args) => ```html` with no result type | Inline beside other code | Built, unreleased |
| `fn view() => ```live` | A component's live view | Planned |
| `fn styles() => ```css` and `fn script() => ```javascript` | The only home for style and script code, placed with `<k:>` | Planned |

The fence names the result type, so declaring one is a compiler warning. `{ }` inserts values. Values reach scripts through `data-` attributes. Unknown `<k:>` names are errors. `json` and `html` are core types, in console programs too. In the component sketch above, the `html` fence is the server-rendered form and `live` is the enhanced one.

## Request trace

1. **GET /issues/7**. Match the method and path with `kscript/router`, parse a positive ID in `kscript/web`, authenticate through middleware and load issue 7 inside the caller's scope. Return 404 for an absent or hidden record. Check close permission separately. Keep the revision alongside the record, outside `Issue`. For an open, closable issue build a scoped snapshot with key `issue-7`, revision 12, one allowed action and a session-bound CSRF token specific to this instance. Otherwise render a read-only card.
2. Render the control as a submit button inside a real POST form targeting `/issues/7/close`. Supply hidden token, instance, action and revision fields. Reject nested forms. Serve the layout and card as private, non-cacheable HTML. No client state blob, credentials or inline event code is needed.
3. **POST /issues/7/close**. Require the correct method, bounded form body and supported content type. Authenticate again, check origin and CSRF against trusted session state, reload the scoped record and recheck policy. Reject duplicate fields, a mismatched key or action, malformed revision and unexpected inputs. In particular, `close()` accepts no application fields. Never bind submitted `id`, `closed` or method names to server state. A stale revision returns 409 with current authorised state, even if another request already closed the issue.
4. Feed the validated change to `apply` once. Atomically check session, scope, permission, open status and revision 12 while setting closed and incrementing the revision. Pass the affected count to `saved`. Zero means conflict, storage failure means 503. After one change reload and `refresh` the same instance at a higher revision. A failed reload cannot claim success. Never retry the mutation to recover the response.
5. For plain forms return 303 to `/issues/7` on success. For an explicit fragment request return the refreshed card and revision 13. Vary responses by representation. Return 403 for denied actions or CSRF failure. For actions with fields return 422 with escaped safe values, field messages and a focusable error summary. Use the same checks for both representations.

## Delivery order and ownership

1. **Compose the page first.** In `kscript-libraries`, extend `libraries/kscript-web/src/index.kscript` with an opt-in typed response adapter alongside the existing string path. Keep the sealed conversion in `kscript/view`. Build a proposed `examples/issues-web/` using a hand-written POST handler and form. Prove the full request trace without browser scripts before adding syntax.
2. **Narrow dispatch.** In `kscript-lang`, extend member parsing and `src/modules.rs` lowering so only explicit actions enter the generated enum and typed state-returning `apply`. Parse `action close()` as a component method with an explicit exposure flag. Lower `on:click={close}` on submit buttons to a verified form binding. Keep helpers callable locally. Reuse the typed path in `src/views.rs` and `src/view_html.rs` for component bodies. Check handler references against the exposed set and emit typed control calls. Reject missing control mappings before serving. Share source spans with `src/lsp/` for completion, rename and go-to-definition. No router, HTML renderer, session or DOM implementation enters the VM.
3. **Connect the libraries.** In `libraries/kscript-live/src/{types,index}.kscript` adapt allowed actions and bindings to scoped snapshots. Have `kscript/view` emit sealed form markup from checked values. Keep CSRF and revision fields separate from action parameters. Decode required, optional and defaulted arguments once, reject unknown keys and run domain validation before writing. Wire response selection into the existing lifecycle. Avoid a second dispatcher.
4. **Enhance optionally.** Ship a separate same-origin module in `libraries/kscript-live/assets/`. Intercept only marked forms when supported. Capture the submission before disabling controls, mark the card busy, announce progress and restore controls on every exit. Serialize mutations per key. Bind fields by declared name, defer changes until submit by default and debounce opt-in read-only previews by 250 ms. Cancel superseded previews. Never debounce a destructive action.
5. **Patch by identity.** Match the expected root key and request sequence before patching. Drop older revisions and obsolete responses. Preserve focused inputs, selection and unsent edits by stable child keys. Duplicate keys or invalid fragments trigger a fresh GET. Emit scoped, allowlisted events such as `issueClosed` only after confirmation. A listener may refresh a list, never invoke an arbitrary server method. Opt-in optimistic changes keep a rollback snapshot. Restore it on rejection, reconcile conflicts from the server and fetch current state after uncertain network failures.

### The optional client

Built in `kscript/component` (22 December). Where it differs from steps 4 and 5 above, this table wins.

| Topic | Built |
| --- | --- |
| File | `client/component.js`, served by the application from its `--public` folder. It has no dependencies and no build step |
| Marks | `component.enhanced` or `component.region` writes `data-live-*` attributes. No new syntax |
| Request | The same form POST with the header `X-KScript-Component`. The header picks the answer and never what is allowed |
| Answer | 200, 409 or 422 with the one component at an equal or higher revision. Anything else changes nothing on the page |
| Repeated or invalid answer | One GET of the component's own address. The page is never reloaded, because that would lose unsaved text elsewhere |
| Uncertain result | One GET. The POST is never sent again by the client |
| Event | One fixed event, `component:saved`, after a confirmed change. It carries the ID, action and revision |
| Policy | The application declares the exact `component.policy` in its manifest. The default policy still blocks scripts |
| Not built | Optimistic changes with rollback, and debounced previews. Both are opt-in and need their own design |

## Migration and proof

Migrate one route at a time. Inventory existing callable members, mark only published actions and move helpers out of the exposed set. Diagnose legacy handler references with a suggested edit. Keep existing data views and manual live forms working during the experiment. Disable enhancement independently, then revert to the manual handler if needed. Adopt library changes through the catalogue compatibility PR and tag plus SHA-256 in `catalogue.json`.

- Extend `tests/view_html.rs`, `tests/component_dispatch.rs`, `tests/view_handler.rs` and `tests/lsp.rs` in the language checkout. Cover invalid slots, unsafe contexts, private handlers, wrong arguments and exact diagnostic spans. Compare VM and standalone output. Check profile availability explicitly.
- Extend library `tests/live-lifecycle.test.kscript`, `tests/webstack-site.test.kscript` and `tests/webstack.py`. Submit revision 12 twice concurrently. Require one write, one conflict and final revision 13. Test revoked access, forged fields, token mismatch, failed reload and unchanged revision after reported success.
- Add browser cases with scripts off and on. Verify redirect versus fragment, escaped hostile titles, double-click suppression, reordered responses, debounce, focus, loading cleanup, rollback and one confirmed event. Measure added script bytes and request latency separately before enabling enhancement by default.
