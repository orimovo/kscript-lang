# The host says that the operator runs a migration (09-107, host half)

| Change | Where |
| --- | --- |
| `kscript db migrate`, `rollback` and `fresh` start the provider with `KSCRIPT_OPERATOR_MIGRATION=1` | `src/program_command.rs`, `src/service.rs` |
| The name is removed from every provider environment before the host decides | `src/service.rs` |
| Threats and guards | [docs/security.md](../docs/security.md#the-operator-runs-a-migration) |

Checks: `tests/operator_mark.rs`, `a_provider_hears_of_the_operator_only_from_the_host`, `only_the_database_actions_that_run_migrations_mark_the_provider`.

| Left open | |
| --- | --- |
| Provider half | kscript-libraries makes and drops views only with the mark. 09-107 stays unticked until then |
| `kscript test` | It gets no mark, so a test cannot run a migration that makes a view. Ruled but not built: the command runs the project's migrations on each throwaway database first. A test that migrates with a list of its own would then meet a history that differs |
| Deployment | A built migration program that calls `database.migrate()` gets no mark, so a view cannot be deployed yet |
| End to end | No test here can use a stand-in `kscript/database` with host grants. The library tests cover the real command |
