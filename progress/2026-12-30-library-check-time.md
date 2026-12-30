# Less time to check an unchanged library

30 December 2026. The files of a project's copy are judged as they were read: they are no longer written into a package file and parsed back. The encoder copies what needs no escape in runs. The signature, digest, size and file rules are checked as before.

Measured with a release build with a throwaway publisher's key on Linux x64, 4 cores: `kscript run` of a program that imports the libraries and prints one number, CPU time of 200 interleaved runs, the middle 160. What lines without `path` cost over the same libraries in folders:

| Libraries | Before | After |
| --- | --- | --- |
| 10 (156 kB) | 2.5 ms | 1.5 ms |
| 30 (659 kB) | 10.4 ms | 6.3 ms |

Gaps: Windows and macOS were not measured. The library sources were those of the catalogue on this computer.
