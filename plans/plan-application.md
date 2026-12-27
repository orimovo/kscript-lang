# From one script to an issue tracker

[Implementation sequence](plan-index.md) · [Page and component](plan-web.md) · [End-to-end checks](plan-integration.md)

Retain `kscript main.kscript` for a single script. Today [the generators](../docs/scaffolding.md) can create CLI, web, API and full-stack starters. Add the following as a full-stack example and an optional generator preset once it passes the integration checks. Never require this layout to resolve imports.

## Application-owned files

Proposed tree for `kscript-libraries/examples/issues-web/`. Keep the existing in-memory `kscript-lang/examples/issues/` as a small, fast policy and notification test. Share expected outcomes, not copies of framework sources.

```text
kscript.json                   entry, environments, dependencies, scoped grants
kscript.lock                   reviewed production graph
main.kscript                   construct dependencies and register routes
routes/web.kscript             show and closeIssue
routes/api.kscript             optional JSON representation, same policy
app/Issues/Issue.kscript       Issue and IssueId
app/Issues/IssueStore.kscript  contract, database adapter and row mapping
app/Issues/CloseIssue.kscript  scoped update and notification intent
app/Issues/IssuePolicy.kscript access rules
components/IssueCard.kscript   action and display state
views/Site.kscript             layout
views/IssuePage.kscript        page composing the card
jobs/NotifyClosed.kscript      retryable delivery
database/migrations/           ordered schema changes
public/                        static assets only
tests/                         fake store, HTTP and browser fixtures
```

Use explicit imports and `export` for public symbols. Keep route registration at startup, outside model files. Avoid implicit directory scans, ambient service lookups and global mutable request state. Check case-exact paths on Linux and a case-insensitive volume. Reject collisions before packaging. Keep configuration validation at startup and secrets outside generated files and web roots.

## Wire one dependency

Proposed syntax after [behaviour contracts](plan-language.md). Fragments share declarations across files. `Session` comes from the application's verified authentication adapter. `WriteResult` separates a conflict from an unavailable store. The HTTP handler maps either case before asking the view to render.

```text
enum WriteResult { saved, conflict, denied, unavailable }

interface IssueStore {
    fn saveClosed(session: Session, id: int, expected: int, closed: bool): WriteResult
}

fn closeIssueRecord(issues: IssueStore, session: Session,
                    issue: Issue, revision: int): WriteResult {
    let next = IssueCard.apply({issue: issue}, IssueCard.Action.close, {})
    return issues->saveClosed(session, id: issue.id,
        expected: revision, closed: next.issue.closed)
}
```

This adapter belongs in the web layer. Move the write and outbox orchestration into `CloseIssue.kscript`. The application layer accepts typed data and has no dependency on component markup. Compose dependencies explicitly in `main.kscript`. Pass a database-backed store in production and a recording fake in tests. An adapter with the wrong revision type must fail at the call site. Check that an unauthorised request never calls the mutation.

## Models, ids and accounts

```text
model User {
    id: db.Id
    profile: HasOne<Profile>
    posts: HasMany<Post>
}
model Comment { target: Post.Id | Video.Id }
User->with([.posts])->find(id)
```

| Area | Rule |
| --- | --- |
| Ids | A type from the database library that each model's id builds on |
| Tables | The name comes from the model name |
| Rows | Typed. `where` and `findBy` take a field |
| Relations | One to one, one to many, many to many and polymorphic |
| Returning models | A model must be `exposed`. Unexposed nested models are skipped and the editor says so |
| Passwords | `kscript/auth` owns them. Minimum length 15. A project may lower it to 8, never below, with `passwordMinimum` of the provider (decided 26 December 2026) |
| Sign-in cookie | `SameSite=Lax` by default, `Strict` through configuration or parameters |

**Accept** when an unexposed model cannot be returned, a relation loads in a bounded number of queries and the cookie setting changes only through configuration.

| Part | State (22 December) |
| --- | --- |
| Exposure | Built: `model X(exposed)`, untyped results refused, nested unexposed models left out with `KS_SKIPPED`, composing an unexposed model into an exposed one refused ([rules](../docs/language.md#exposed-models)) |
| Library handle types | Decided by the user: a block library's own `handle` type, such as `web.Response`, stays trusted. Its `map` and `any` fields are not checked |
| Ids | Built in the compiler: `Post.Id` from the library's `Id`. Two models' IDs do not mix |
| One to one, one to many | Built in the compiler ([rules](../docs/language.md#model-ids-and-relations)). `with` is a `kscript/orm` change: one query per named relation, however many rows |
| Two linking fields | Built in the compiler: `orm.HasMany<Post>(by: .author)`, required only when the choice is ambiguous |
| Many to many | Built in the compiler: `orm.ManyToMany<Tag>` over a hidden table, or `(through: PostTag)`. The hidden table is `post_tag` with columns `post` and `tag`. `kscript/orm` creates it from `linkSchema` in an ordinary migration |
| Account defaults | Already in `kscript/auth`: 15 characters unless `passwordMinimum` lowers it (8 at least), checked by the provider, and `SameSite=Lax` with `Strict` by parameter or `http.sessionSameSite` |

Decided by the user (22 December):

| Question | Answer | Where |
| --- | --- | --- |
| Table name without `table:` | The model name in snake case plus `s`: `BlogPost` is `blog_posts`. No other plural rules. `table:` overrides | `kscript/orm` |
| A relation in JSON | Not loaded: left out. Loaded: the rows under the field name, such as `"posts": []` | `map->jsonAs` in the compiler, used by `kscript/orm` |

| Part | State (22 December) |
| --- | --- |
| Polymorphic | Built in the compiler: `target: Post.Id \| Video.Id` holds `{type, id}`, and `HasMany<Comment>` matches both ([rules](../docs/language.md#the-id-of-one-of-several-models)). Storage is a `kscript/orm` change |
| Rows | A library result `list<Self>` is a list of the model. `where` and `findBy` are a `kscript/orm` change |

The value's shape was not decided in this plan. `{type, id}` with a required `match` is the strict choice and is open to the owner's review.

## Package work in kscript-libraries

Each row is a separate reviewable change. Paths below start at `libraries/kscript-`. Reuse current APIs first. Add wrappers only where the new compiler supplies a stronger contract.

| Packages | Implementation | Acceptance |
| --- | --- | --- |
| `routes`, `router`, `middleware`, `web` | Register GET and POST from the [web example](plan-web.md). Unify path parsing and typed inputs. Compile middleware against a typed continuation and result. Declare listener rights only on the reviewed adapter | Reject duplicate keys, invalid IDs, wrong methods and excess body size before dispatch. Trace a rejected request through the same route table |
| `auth`, `policy` | Resolve a trusted session and team, scope reads by membership and recheck permission at write time. Keep policies explicit in routes and jobs | Two sessions cannot read or close each other's issues. Revoking a right after GET prevents POST |
| `migration`, `sql`, `orm`, `query` | Create issue, owner, revision and outbox columns with keys and constraints. Reuse model schema rules. Add typed projection into Issue, typed pages and a batched owner relationship loader. Bind parameters through existing drivers | Rehearse empty install and upgrade. Page 20 issues with at most one extra owner query. Check bad ownership, invalid rows and concurrent edits with a disposable database |
| `job`, `queue`, `worker` | Reuse typed jobs and queue retry policies. Store one IssueClosed event in the update transaction. Dispatch from the outbox after commit. Record delivery using a unique team, issue and revision key | A crash after enqueue can redeliver. Require an idempotent sink or deduplication at the destination. A rolled-back write queues nothing |
| `view`, `html`, `live` | Keep rendering and the optional browser adapter in packages. Reuse scoped snapshots and real forms | Same write and validation with enhancement disabled. No state mutation from GET |
| `test`, `ide`, `docs` | Add fake repository and job fixtures, route and action navigation, typed examples and a runnable walkthrough | Regenerate a starter offline, run it from the locked graph and verify production output omits developer tools |

For the proposed ORM layer, lower a checked relation into a bounded batch query. Keep explicit SQL available for complex cases. Never fetch by reading a property.

```text
let page: Page<Issue> = issues->pageFor(session, limit: 20)
let owners = issues->ownersFor(session, page.items)
```

For jobs use the existing block shape. The helper below represents the application's idempotent delivery adapter. Only pass stable identifiers, never a browser snapshot or credentials.

```text
queue Notices(retries: 3, backoff: 30s) {}
job NotifyClosed(queues: [Notices]) {
    team: int,
    issueId: int,
    revision: int

    fn handle(item: NotifyClosed): bool => deliverOnce(item)
}
```

## CLI and migration

Extend `src/starters.rs`, `src/web_starter.rs` and `src/make/` after the example stabilises. Use the existing package command host for migration, queue and test commands. A proposed `kscript make app tracker --issues` should produce the minimal tree, show required grants, refuse overwrites and print the next local checks. Add a dry-run listing and deterministic output tests. Never contact a database or enable deployment during generation.

Migrate a hand-written GET first. Introduce the store adapter around the current queries, then switch POST and event delivery under the same policy. Change one route at a time. Preserve existing URLs, cookies, field names and database keys. Remove legacy handlers only after the [rollback rehearsal](plan-release.md).

## Relay crypto and step-up sign-in

Steps 20 and 21, proposed. Both live in kscript-libraries (provider and package). The compiler gains no crypto.

| Step | Adds | Accept |
| --- | --- | --- |
| 20 | `kscript/crypto`: `verifyEd25519(publicKey, message, signature)`, `signEd25519`, `ed25519KeyPair`. Public key as `ssh-ed25519 …` text or 32 bytes in base64. Signature in standard base64. The message is UTF-8 text | RFC 8032 vectors with text messages pass. A changed message, key or signature is false. Malformed or other key types are refused without echoing input |
| 21 | `kscript/oidc`: `begin` takes `prompt: "login"` and `maxAge`. The provider stores them, requires `auth_time` when `maxAge` was sent, and returns it from `finish` | Missing, malformed or old `auth_time` fails. `sub` is still `Account.subject` |

Signing is for apps and test fixtures. The relay only verifies. The app still checks that `sub` is the signed-in user and that `auth_time` is at or after its own step-up start.

Already available, so do not rebuild:

| Need | Use |
| --- | --- |
| SHA-256, HMAC, constant-time MAC check | `kscript/crypto` `sha256`, `hmacSha256`, `verifyHmacSha256` |
| Random ids and nonces (256-bit) | `kscript/crypto` `randomToken`, `randomUrlToken` |
| base64url of text | Built-in `toBase64Url`. Relayed standard base64 frames pass through undecoded |
| Route throttle | `shared.take` with the `middleware.throttle` guard |
| First writer wins | `shared.add` |
