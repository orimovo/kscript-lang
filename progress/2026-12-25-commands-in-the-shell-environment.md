# A library's command runs in the environment of the shell

Found while the merges of the second train were read. Both faults are on main since [#351](https://github.com/orimovo/kscript-lang/pull/351).

| Fault | Cause | Now |
| --- | --- | --- |
| `KSCRIPT_ENV=local kscript db migrate` ran with the settings of the default environment, such as staging | `src/program_command.rs` started the settings without asking for the environment | It takes `local`, `dev` and `ci` from `KSCRIPT_ENV`. Any other name is refused, as before. Test: `project_blocks::a_command_runs_in_the_environment_of_the_shell` |
| The [attack suite](../tests/attacks/attacks.py) with a database and sign-in has not run since kscript-libraries 168 ([51712111223](https://github.com/orimovo/kscript-lang/actions/runs/51712111223)) | The catalogue left out `kscript/orm`, which asked for 0.17.0. Behind that, `data.kscript` gave `create` an ID, which it no longer takes | `data.kscript` lets the database number the row. The catalogue has `kscript/orm` again with kscript-libraries 169 |

Open: only pushes to main and the nightly run start the attacks with a database, so a train sees such a break after it has landed. A library's command refuses a name such as `staging` in `KSCRIPT_ENV`, which `kscript run` takes. A `.env` file that names `production` is not refused.

Check: `cargo test --features host,ide --test it project_blocks`, and `python3 -B tests/attacks/attacks.py KSCRIPT --targets build,vm --service PROVIDER` with a catalogue of libraries `1378088` without the `kscript` ranges.
