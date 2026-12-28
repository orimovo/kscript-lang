# Name a target the deploy lock cannot check, under one time limit

`kscript deploy --lock` asks each target for its `steps(deploy:)` programs.
A target that failed to answer was skipped without a word. It is now named on
stderr with its diagnostic code, and the lock is still written. The targets
share one 5 second limit, where each had its own.

`tests/deploy_steps.rs` locks four targets that never end. It checks the four
notes and that the lock does not wait for each.
