# The compiler reviews kscript/io 0.5.5 (01-078)

0.5.5 refuses to rotate when `--read` and `--edit` give different folders, or where the old files cannot all be listed. Only its digest is added: no package or host gains a right.

Check: `python3 -B tests/io_files.py KSCRIPT` in kscript-libraries with a kscript of this revision.
