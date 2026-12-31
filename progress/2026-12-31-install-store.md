# A developer install fills the store

A fresh install had the catalogue but an empty store, so a line without `path` needed the network the first time.

- The bootstrap downloads the bundle that the pinned catalogue's signed index names. The setup program also carries it.
- Setup's last step runs `kscript --fill-store`, which checks it with the code of `kscript update`. No second verifier.
- A failed check stops the install. A failed download or an unwritable store does not.
- An upgrade by `kscript update` is unchanged.

Checks: `newest::take::tests::a_setup_fills_the_store_from_its_bundle_once_and_refuses_another`, `tools/test_catalogue.py`.

By hand on 31 December, Linux x64, `catalog/1391.1`, with the proxy pointing nowhere: setup put 111 libraries in the store, then a line without `path` passed `check --offline` and `lib get --offline`. A changed bundle stopped setup.

The [Fresh install](../.github/workflows/fresh-install.yml) workflow runs `tools/fresh_install.py` on Linux, macOS and Windows: the real install scripts against a setup of the branch, then a project with every proxy closed. `lib add` and `make app` are not in it yet.

Not checked: the install scripts against a published release.
