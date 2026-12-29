# The compiler reviews kscript/io 0.5.6 (01-078)

0.5.6 fixes the order of rotated logs: a new one could be deleted before an older one. Only its digest is added: no package or host gains a right.

Check: `python3 -B tests/io_files.py KSCRIPT` in kscript-libraries with a kscript of this revision.
