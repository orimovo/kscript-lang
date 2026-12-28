# The compiler reviews kscript/io 0.5.4 (01-078)

0.5.4 adds `io.appendRotating`, which renames a full or old file and keeps the last ones, under the `--read` and `--edit` that the run gives. Only its digest is added: no package or host gains a right. The file of `--log-file` is not rotated.

Check: `python3 -B tests/io_files.py KSCRIPT` in kscript-libraries with a kscript of this revision. An older compiler refuses the new copy.
