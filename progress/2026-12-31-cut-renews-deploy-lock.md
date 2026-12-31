# A cut stops for a server that the site's deployment does not name

0.24.0 pinned a catalogue with a new `kscript/server`, and `site/deploy` still
locked the old one. Main was red and the documentation site was not deployed.

The first job of `cut-release.yml` now stops for that, before anything is built
and in a dry run too (`tools/site_deploy.py --check-server`). The lock stays the
human review of a new server, so the cut does not renew it. `--raise TAG` writes
the files of the pull request that does. A CLI with the publisher's key needs a
filled store for `--refresh-lock`, which the tool now fills and says in its help.
