# A deployment says when it could not check the address

A program that cannot be read or compiled here, and a target of another
provider, passed `deploy --plan` and `--lock` in silence. Both now say that the
address was not checked (`notes` of the plan, a NOTE at the lock), only where
the project has `kscript/auth` and no origin names that environment.

Regressions: `an_address_that_was_not_checked_is_said_to_be` in
`tests/deploy_steps.rs`, and `tools/fresh_install.py` with a program that does
not compile.
