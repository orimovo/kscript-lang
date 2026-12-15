# Toolchain snapshot

The authoritative packages are in [orimovo/kscript-libraries](https://github.com/orimovo/kscript-libraries/tree/ad897e0fb8388bb9c9d5b45fafc5dab4a09469c4/libraries). The toolchain keeps a reviewed snapshot of only the files needed for the offline catalogue, developer tools and web starter. Change the packages upstream first. Update the commit in [CI](../.github/workflows/ci.yml) and this link together, then copy the corresponding files. CI compares every vendored package file with that exact revision. Keep LF endings.

The default build omits these packages. MCP and LSP have separate feature flags. The host feature supplies the web starter and checks the exact source of adapters that call host operations. Editing an adapter requires a new reviewed toolchain snapshot. Applications and ordinary libraries can change independently.
