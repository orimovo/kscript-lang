# Claude cloud sessions

[`tools/cloud-setup.sh`](../tools/cloud-setup.sh) prepares a Claude Code cloud machine for work on kscript-lang and kscript-libraries. It runs as root on x86_64 Ubuntu, needs no clone and may run again.

## Set up an environment

1. At claude.ai/code, create or edit a cloud environment.
2. Paste the script into its "Setup script" box.
3. Add both `orimovo/kscript-lang` and `orimovo/kscript-libraries` to the session. The KScript installer needs both.

The box holds a copy. Paste the script again after it changes here.

## What it installs

| Item | Version from |
| --- | --- |
| Build tools, PostgreSQL, Redis, a virtual screen and valgrind | Ubuntu |
| Rust for the compiler, with rustfmt, clippy and the targets for musl Linux and Apple Silicon | `rust-toolchain.toml` on main |
| Rust for the libraries | `libraries_rust` in the script. Keep it in step with the library workflows |
| cargo-nextest | `tools/nextest.py` on main |
| `kscript`, in `/opt/kscript` | the newest release that `install.sh` on main names |

The targets match `rust-toolchain.toml`, so the first Rust command in a checkout does not stop to fetch one.

Tests still run on GitHub. See [quality gates](ci-cd.md).
