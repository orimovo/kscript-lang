# Cutting a release picks the catalogue

`cut-release.yml` pins the newest signed `catalog/*` release, verifies its signature and digests and locks `site/` again. The release run tests the compiler against that pin before it publishes. No pull request raises the pin on its own, and the nightly compatibility run stays as a warning. [Decision](../docs/packages.md#which-catalogue-a-release-takes). Tests: `tools/test_catalogue.py`, `tools/test_publish_release.py`, `tools/test_catalogue_watch.py`.

Not checked: a real release cut, and the signature check against a published catalogue with the publisher key.
