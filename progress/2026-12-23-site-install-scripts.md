# The site serves the installers

The site build now publishes `/install.sh` and `/install.ps1`, byte for byte from the repository, as `text/plain; charset=utf-8`. Installer contents are unchanged.

| Check | Command |
| --- | --- |
| Built bytes match the repository, no versioned copies | `python3 -B tools/test_docs_site.py` |
| Content type and headers under a real nginx | `NGINX_REQUIRED=1 python3 -B tools/test_site_nginx.py` |

Not done:

- Not deployed. Production gets them with the next release tag.
- The site, README and `kscript` updater still point at `raw.githubusercontent.com`.
- The installers still download the release files and library catalogue from GitHub releases. `install.ps1 -Update` reads the version from `install.sh` on `raw.githubusercontent.com`, as does `src/update.sh`.
