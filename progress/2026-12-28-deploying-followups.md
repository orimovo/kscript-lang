# Programs before a deployment: two follow-ups (15-031)

The temporary files of a plan are kept fresh while the programs of `steps(deploy:)` run. `kscript deploy --lock` refuses a program that no `--step-exec` grant could name, and more than 16.

Checked: `tests/deploy_steps.rs`, `a_program_that_cannot_be_granted_is_refused_at_the_lock`. Open: `kscript/run` itself refuses a seventeenth program while it builds the setup, so for a run environment the lock does not say that one until the library leaves the count to the CLI.
