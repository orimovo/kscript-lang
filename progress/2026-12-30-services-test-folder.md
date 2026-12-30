# `kscript test` keeps a fetched services program out of the project

After `kscript update` brought a newer kscript-services, `kscript test
--service local` put its private copy in `.kscript/services-test`. A test that
expects a project without `.kscript` then failed. The copy now goes to a new
folder of the owner alone in the temporary folder of the system. It is removed
when the command ends, also after a failure. With the installed program nothing
is copied, as before.

The comment above `program()` no longer says that the bytes never come from the
network: nothing is downloaded there, but `kscript update` may have brought them.

Checked: the unit test
`a_fetched_program_is_tested_from_a_private_folder_that_goes`,
`tests/local_service.rs`, Linux.

Gaps: a signal that stops the command leaves the folder for the system's own
cleaning, and a temporary folder mounted `noexec` needs `TMPDIR` set to another
one. A whole `kscript test` with a fetched program was not run here.
