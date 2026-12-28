# Script directory fixture

Jobs 161589421377 and 161589421236 launched the standalone test through
a Windows short user name and the macOS /var symlink. The VM passed but
the standalone path used that alias. Launch via the canonical directory
after the VM check. Keep both exact output assertions and the denial case.

Passed rustfmt --edition 2024 --check tests/language.rs and git diff --check.
Recheck language::the_system_and_the_scripts_folder_need_no_grant on both hosted systems.

Local host test passed with KSCRIPT_TEST_NO_OPT=1 cargo test --locked --features host,ide --test it language::the_system_and_the_scripts_folder_need_no_grant -- --exact.

After #578 landed, the runtime resolves the standalone folder itself.
Restored the original test unchanged to exercise the alias path on both
platforms. Run the same local test above and check both hosted platforms.
