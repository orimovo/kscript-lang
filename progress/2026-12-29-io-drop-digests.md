# The compiler no longer reviews kscript/io 0.5.4 and 0.5.5 (01-078)

Both could delete the newest rotated log before an older one, and neither is in a released catalogue. Their digests are removed, so this compiler refuses them as copies it has not reviewed. 0.5.6 stays. No package or host gains a right.

Check: `python3 -B tests/io_files.py KSCRIPT` in kscript-libraries with a kscript of this revision.
