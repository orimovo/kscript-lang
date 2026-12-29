# `--exec` prints its line only when PATH or a link chose the file

`kscript` printed `--exec NAME runs FILE` whenever the canonical path was spelled
differently from the typed one. Windows spells every canonical path with `\\?\`,
so the line came for every `--exec` there, and two kscript-libraries tests that
read the first lines of standard error failed (`tests/process_run.py`,
`tests/file_uploads.py`).

Now the line comes for a name that `PATH` finds and for a path through a link.

Check: `process::tests::only_path_or_a_link_choose_another_file`. Windows is
checked by CI only.
