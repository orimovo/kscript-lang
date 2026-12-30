# The end-to-end run on Windows and macOS

30 December 2026. `tools/release_run.py` installs a kscript built with the publisher's key and uses the published libraries: a new project without libraries in git and a clean computer, a project with paths and `lib vendor` there and back, `kscript update` with its lists and services, and uninstall. [release-run.yml](../.github/workflows/release-run.yml) runs it on Windows x64 and macOS ARM64, by hand only, with read access and no secret.

Gaps: the installer is the setup of the same build, not the download by `install.sh` or `install.ps1`, which fetch a published KScript. No published library is newer than the pinned catalogue today, so no `lib update` has a version to move. Until CRLF is read as LF in a lock, the Windows run writes a `.gitattributes` by hand.
