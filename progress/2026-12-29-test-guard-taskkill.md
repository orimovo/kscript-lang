# What ends a test's program on Windows

The guard between `kscript test` and a program it starts runs `taskkill.exe` of the runner's `SystemRoot`. A `SystemRoot` among the program's own variables no longer chooses it. The runner gives the guard its own under `KSCRIPT_TEST_SYSTEM_ROOT`, which the program does not get.

Check: `test_abilities::the_variables_of_a_program_do_not_choose_what_ends_it`, Windows only.
