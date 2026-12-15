# Toolchain snapshot

The authoritative packages are in [orimovo/kscript-libraries](https://github.com/orimovo/kscript-libraries/tree/781bc90cc0a58404fab9196d4865ac130428cf48/libraries). The toolchain keeps a reviewed snapshot of only the files needed for offline developer tools and the web starter. Change the packages upstream first. Update the commit in [CI](../.github/workflows/ci.yml) and this link together, then copy the corresponding files. CI compares every vendored package file with that exact revision. Keep LF endings.

The default build omits these packages. MCP and LSP have separate feature flags. The host feature supplies the web starter and checks the exact source of adapters that call host operations. Editing an adapter requires a new reviewed toolchain snapshot. Applications and ordinary libraries can change independently.
