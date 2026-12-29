# What a lock is asked for

- A program that does not lead the lock now holds to the recorded `allowPlainHttp` as it does to `http`. Test: `plain_http::a_program_that_does_not_lead_the_lock_holds_to_it_too`.
- Without a lock, a delegated `service` or database, `allowPlainHttp` and `http.redirectOrigins` now give `KS_LOCK_MISSING` where `kscript.lock` is asked for, not for the development lock or tests, as [packages](../docs/packages.md) says of any right. Test: `plain_http::without_a_lock_no_right_is_used`. A project that delegates a service and has no lock has to run `kscript lock` once.

Not checked: other `http` settings without a lock, Windows and macOS.

`kscript lock` on a terminal now lists what each package gained and lost, as its JSON already did. Test: `plain_http::a_lock_on_a_terminal_shows_what_was_given_and_taken`, Linux only.

The load before a rename in a `bootstrap` project now also refuses a re-export that the held program did not have. No test of its own.

The last check of a right now also covers the body that makes the call itself, not only one that leads to it. Test: `package_authority::a_package_with_the_service_alone_saves_and_replaces_no_file`.
