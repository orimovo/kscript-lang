# Prove one feature across both repositories

[Implementation sequence](plan-index.md) · [Application](plan-application.md) · [Web](plan-web.md) · [Runtime](plan-runtime.md)

Build this test in stages. The existing `examples/issues/` demonstrates team isolation and deduplication in memory. The proposed `kscript-libraries/examples/issues-web/` supplies the HTTP and database fixture. Keep a single schema, seed and expected-response set for functional checks and the [performance runs](plan-runtime.md#3-compare-the-same-issue-tracker).

## Freeze the contract before writing the compiler feature

- Seed teams 7 and 9 with separate issue 7 rows keyed by team and issue ID. Both start open at revision 12. Use different titles, including a title containing quotes, Unicode and HTML. Create local sessions for an editor, a read-only member and a user without access. Never derive team from submitted data.
- Use `struct Issue { id: int, title: string, closed: bool }`. Store the revision, team and authorisation data outside the public record. The application passes `IssueCard` a scoped Issue. The proposed `action close()` accepts no application parameters and returns the next component state. Only a validated action can produce a write.
- POST the generated form once. Require one affected row, revision 13 and exactly one outbox entry keyed by team, issue and revision. A second request using revision 12 returns 409 and creates no entry. A worker retry can deliver only one visible notification to the test sink.
- Run with a recording store before a disposable SQL service. Reuse the same expectations for the hand-written handler, compiled component and optional enhanced client. Compare parsed markup and public headers, masking only issued tokens and request-specific IDs. Separately validate every token against its session and instance.

## Build the test chain

| Boundary | Positive test | Failure test and expected observation |
| --- | --- | --- |
| Dependency resolution | Select reviewed catalogue, restore offline, check entry and test lock, build with only declared effects | Change a locked package or remove a required grant. Stop before the handler or provider runs |
| Compiler and tools | Inspect Issue and the close action. Rename title across template and code. Check CLI and editor spans | Misspell closed, supply a wrong callback result or bind an ordinary helper as an action. Compilation fails at the relevant source token |
| Rendering | GET /issues/7 emits escaped title, one scoped form and correct POST target for an editor. Read-only members see no action | Malicious title remains text. Invalid URL context fails checking. Unrelated session gets 404 and no hidden control |
| Dispatch | Valid POST /issues/7/close calls `IssueCard.apply` once. `saveClosed` maps one affected row to `WriteResult.saved` | Wrong method gives 405, forged token or revoked policy gives 403, unknown application field gives 422. No write or event |
| Persistence | Commit conditional update and outbox record in one transaction. Refresh from the authorised read | Race two revision-12 requests. Require one success and one 409. Inject failure between writes and assert full rollback. Report storage unavailability as 503 |
| Response | Plain form gets 303 followed by GET. Enhanced request gets a fresh keyed fragment at revision 13 | Lose the response after commit. Reload by GET without repeating the mutation. Discard an older fragment. Preserve focus through the update |
| Worker | Dispatch typed NotifyClosed from committed event. Record one delivery | Crash between submission and acknowledgement. Retry against the idempotent test sink. Check team scope and bounded retries |
| Runtime | Run with VM, fast executable and native executable where supported. Compare outputs, limits, traces and database state | Cancel a read and exhaust a child budget. No leaked handle, detached task or partial response. Keep the mutation sequential |

## Where the checks run

1. **Language PRs.** Extend `tests/issues.rs`, `tests/records.rs`, `tests/declared_fields.rs`, `tests/view_decl.rs` and `tests/component_dispatch.rs`. Use compiler fixtures for generic hooks. Keep actual web packages in their own repository. Verify negative codes, source spans and the [repair example](plan-agent-tooling.md).
2. **Library PRs.** Extend `tests/webstack.py` and `tests/orm_sql.py` with the disposable fixture. Add a proposed `tests/issues_web.py` that owns setup, separate sessions, teardown and golden assertions. Run browser cases both with and without scripts. Use local transports and isolated data only.
3. **Compatibility CI.** Run the matrix in the [release plan](plan-release.md). Persist the CLI version, catalogue tag and digest, lock digests, OS, architecture, runtime mode, feature flags and failing case ID. Redact session material. Missing services must be reported as untested. Require the full fixture on a supported host before promotion.
4. **Before making the syntax the default.** Confirm typed component output can be passed to the web adapter, that sealed HTML survives a layout call and that existing projects can still run against their old lock. A failed library prerequisite keeps that path experimental. The form-only example must remain usable independently.

The compiler and package changes, browser suite, outbox and benchmark harness above are planned work. A passing Markdown check establishes none of those application properties.

## Relay fixture

Step 25, proposed. A synthetic relay in kscript-libraries, run on a released CLI and catalogue tag with the step 23 test client. Contract source: runner-warden `docs/relay.md`.

| Case | Expect |
| --- | --- |
| Upgrade without a valid bearer and Ed25519 signature | 401, no upgrade |
| Second socket on a stream side | 4409, the first keeps working |
| Another owner's token on a stream id | Refused |
| Frame before pairing | Refused |
| Unpaired 30 s, idle 5 min, frame over 48 KiB | 4408, close, 1009 |
| Remove a machine over HTTP | Its control, stream and pending sockets close. Next upgrade gets 401 |
| 9th pending or 17th open stream, 11th join in the window | Refused (10 allowed) |
| Key check with nothing to report | 204 within 25 s, other requests served meanwhile |
| Add machine with old `auth_time`, another `sub` or a reused step-up | Refused |
