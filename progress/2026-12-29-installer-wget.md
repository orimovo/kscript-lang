# The installer without curl, with Wget2 and BusyBox

Rule: every download stays on HTTPS, redirects too ([install](../docs/install.md)). From TESTGAPS-1.

| `wget` | Before | Now |
| --- | --- | --- |
| Wget2 (the `wget` of some newer systems) | Stopped at `Unknown option 'use_proxy'` | Installs. `--https-only` refuses a redirect to plain HTTP. No proxy is used |
| BusyBox | Stopped at `unrecognized option '--https-only'` and printed its usage | Stops and says to use curl, GNU Wget or the standalone installer |
| GNU Wget 1 | Installs | Unchanged |

With a proxy, Wget2 2.1.0 does not always keep a download on HTTPS, so the installer turns the proxy off for it. Behind a proxy it needs curl.

## Checks

| Command | Result |
| --- | --- |
| `python3 -B tests/installer/wget.py` (Ubuntu 24.04, Wget2 2.1.0, BusyBox 1.36.1) | 4 cases pass in about a second. With the old `install.sh` the first fails |
| `install.sh --production --root DIR` with Wget2 as `wget` and no curl, against GitHub | Installed 0.22.0 |

`package-x64` runs the script on Linux. It installs `wget2` and `busybox` with the CI dependency action.

## `install.ps1`

It had no test. `tests/installer/powershell.py` now runs it against redirecting release hosts: it follows HTTPS, refuses plain HTTP before asking for anything there, and starts no file whose SHA-256 differs. With the scheme check removed, it fails. The script did not change.

It passes with `pwsh` 7.4.6 on Linux. `package-x64` runs it with Windows PowerShell on Windows.

## A proxy with Wget2, later the same day

| | |
| --- | --- |
| A proxy variable is set | The installer stops and asks for curl. Before, it connected without the proxy and said nothing |
| A proxy in a `wget2rc`, of the user or the system | Was still used, `--no-proxy` or not. The installer now passes `--no-config` and `SYSTEM_WGET2RC=/dev/null` |

`python3 -B tests/installer/wget.py` covers both: each of the four variables, and a proxy that only one of the two start files names.

Not covered: macOS, Wget2 versions other than 2.1.0, and the developer downloads of `install.ps1`.
