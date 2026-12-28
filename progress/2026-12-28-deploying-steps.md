# Programs that run before a deployment (15-031, part)

`kscript deploy` runs the programs of `steps(deploy:)` before the plan, after every grant is checked. Each needs `--step-exec`. The library half is `kscript/run` 0.11.5, which puts the plan under `then`, so that a CLI without this refuses to execute it.

Checked: `tests/deploy_steps.rs`, `programs_before_a_deployment_run_first_and_can_stop_it`, and by hand with `kscript/run` and stand-in programs. There is no `serving()` hook.
