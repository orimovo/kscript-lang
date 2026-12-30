# `kscript update` brings the newest signed libraries

The developer profile of a released `kscript` takes the newest signed release of the libraries after its own update, and `--check` says when there is one ([rules](../docs/install.md#the-libraries)).

```sh
cargo test --features host,ide newest::
cargo test --features host,ide update
```

## Still to do

* Replacing `kscript-services` from the newest release.
* No test drives a released build against a release with the lists: there is none that `update` can be pointed at. The parts are tested with a throwaway key.

## Not run

Nothing against GitHub. Windows and macOS.
