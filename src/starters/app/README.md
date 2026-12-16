# Greeting app

Run these commands with the KScript developer CLI from this directory.

```sh
kscript check --locked
kscript test
kscript main.kscript
kscript build main.kscript --out hello --locked
```

The program prints `Hello joan`. Edit the handle in `main.kscript` and run it again. The native `handle` type normalises the name before passing it to the greeting in `models/user.kscript`.

Run `kscript test` to check the examples in `user.test.kscript`. After changing imports or imported files, review the changes and run `kscript lock main.kscript`. Commit the manifest and lock with your source.
