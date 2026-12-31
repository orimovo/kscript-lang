# A cut renews the deployment lock of the site

0.24.0 pinned a catalogue with a new `kscript/server`, and `site/deploy` still
locked the old one. Main was red and the documentation site was not deployed.

`cut-release.yml` now renews `site/deploy/kscript.json` and
`kscript.command-deploy.lock` when the catalogue has another `kscript/server`,
then holds the plan to the grants of `docs.yml` with the test that already does
so. `publish_release.sh` and `require_released_commit.sh` take the two files
from the candidate only if `cut_release.py --renews` finds no change but the
version and sums of `kscript/server`. A keyed CLI needs a filled store for
`site_deploy.py --refresh-lock`, which the tool now fills and says in its help.

Checked on Linux: the renewal from 0.7.3 to 0.7.4 with a keyed build and the
grants test, and `tools/test_publish_release.py`. Not run: a cut.
