# `kscript-services` comes with the developer installation

28 December 2026. Rows 01-100, 06-125 and 08-075. The developer archive and
setup carry the `kscript-services` of the pinned catalogue release, so
`--service local` needs no second download. Production is unchanged.

- `tools/catalogue.py fetch --services` downloads it for packaging and checks
  it against the signed index. `tools/dist.py` checks it again, and `kscript`
  checks it before each start.
- The installer downloads it from the catalogue release, checks its sum and
  hands it to setup. It is not inside the setup program: `kscript update` of the
  releases so far refuses a setup over 32 MiB, and this one would be about
  43 MB on Linux x64.
- The developer archive is about 45 MB unpacked, so `dist.py` allows 64 MiB.

## For the release notes

The developer installer now installs `kscript-services` beside `kscript`. A
copy that you saved there yourself is replaced by the one of the release, and
setup says so.

## Follow up

- `kscript update` and a setup run by hand add no services. They keep the
  installed copy. Run the installer to get them.
