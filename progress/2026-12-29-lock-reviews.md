# What a lock is asked for

- A program that does not lead the lock now holds to the recorded `allowPlainHttp` as it does to `http`. Test: `plain_http::a_program_that_does_not_lead_the_lock_holds_to_it_too`.
- Without a lock, a delegated `service` or database, `allowPlainHttp` and `http.redirectOrigins` now give `KS_LOCK_MISSING`, as [packages](../docs/packages.md) says of any right. Test: `plain_http::without_a_lock_no_right_is_used`. A project that delegates a service and has no lock has to run `kscript lock` once.

Not checked: other `http` settings without a lock, Windows and macOS.
