# Windows after main went in, read again

Somebody who made none of the choices read each merge of main into `feat/desktop-apps`, tried the rights again and took earlier repairs out.

## Repaired

| Fault | Now | Test |
| --- | --- | --- |
| A library brought its own package with the name `kscript/desktop` from its own folder. It counted as the window library, so functions of the application kept their rights there | Only the package that the application itself names is the window library | `a_library_brings_no_window_library_of_its_own` |
| An environment that extends `production` still fetched the window program | A run in one fetches nothing, however it was chosen, and neither does one whose launch setups cannot be read. A command without developer tools fetches only for `dev`, `local`, `ci` or no name | `a_production_of_the_project_fetches_no_program` |
| `"files"` could carry a `.env` file into a packaged app | The build stops. In kscript-libraries | `files_of_an_app_are_inside_the_project_and_not_the_app_itself` |
| A refused call did not name its option for `hostReadLines` and `hostServiceSave`, named one of two for `hostCopy` and `hostServiceReplace`, and `kscript shell` had a wrong one for `hostRedisRead` | One table for a window, `build --app` and the shell | `a_refused_call_names_its_options`, `a_host_operation_requires_its_own_grant` |
| The homepage's window examples gave the window library a service right, so they would stop at the first catalogue with the new library | They run with the library of today and with the next one | `tools/test_site_samples.py`, with both catalogues |

## Tried and refused

- Six rights (read, lines, append, network, program, service) given to `kscript/desktop` in 26 ways: direct, in a list, struct or map, returned, wrapped, through a second library or a library command. All 156 stop at `kscript lock`, on the VM and at `build --app`.
- Seventeen handlers that try to show a hidden `.env` value. No window error, no debugger answer and no built program holds it.
- A changed window program, a window in a service, a second window library and an app whose window program is gone.

## Open

- A breakpoint inside the function of a button does not stop the debugger. The [debugging chapter](../docs/debugging.md) says so.
- `a_program_with_a_service_calls_it_and_gives_it_no_variables` failed once beside 295 other tests and passed six times after that. No window is part of it.
