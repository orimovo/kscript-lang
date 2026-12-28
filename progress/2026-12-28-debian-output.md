# Full output device in the Debian installer check

Linux ARM64 job 161589419026 saw exit 3 where the installer check still
expected an abort. Since 89a2ee09 the panic hook reports a full output device
with KS_IO and exits 3. Require that status and diagnostic and reject KS_CRASH
in production and developer installs with each backtrace setting. This matches
the Linux regression in tests/terminal_output.rs. The full device still enters
the output panic hook, but no longer triggers the old abort.

Checked shell syntax with `bash -n tests/installer/debian12.sh` and all six
calls with a temporary stand-in. The stand-in rejected exit 134, exit 0, a
missing diagnostic and a crash diagnostic. A hosted Linux run of
`bash tests/installer/debian12.sh dist` must exercise the installed programs.
