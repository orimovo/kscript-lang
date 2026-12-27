# Release candidates are joined

`kscript update` takes `--rc`, `--stable` or a release, and the installers name the newest final release and the candidates. Rules: [install](../docs/install.md#update-kscript).

Checked on macOS: the `update`, `versions` and documentation tests and `tools/test_cut_release.py`. Not run: the installer smoke tests, on any system, and the PowerShell installer.
