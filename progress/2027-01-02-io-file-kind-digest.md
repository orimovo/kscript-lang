# Review the io library that reads lines as a list and tells a file from a folder

`kscript/io` 0.5.7 adds `readLines`, `isFile` and `isFolder` (A-112, A-113). It calls host functions, so the compiler accepts it by the digest of its entry file. The digest is added to `REVIEWED` in `src/modules.rs`; the earlier ones stay for released libraries.

The three functions use `hostRead` and `hostStat` only, which `readText` and `exists` already use, so no new right and no new host call.

Check: with a compiler built from this change, `python3 -B tests/io_files.py KSCRIPT` of kscript-libraries on the branch `fix/io-file-kind` passes. Not checked: Windows and macOS.
