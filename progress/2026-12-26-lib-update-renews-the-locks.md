# `lib update` renews the locks

## Found

| What | Detail |
| --- | --- |
| Gap | `lib update` moved the libraries and wrote neither `kscript.lock` nor `kscript.dev.lock` |
| Shown by | The 0.17.1 `fullstack` and `api` starters moved to `catalog/981.1`: `kscript test` ended with `KS_LOCK_DRIFT` |
| Why only now | 981.1 is the first catalogue since 0.17.1 that moves a library the tests reach |

## Changed

| Rule | Detail |
| --- | --- |
| Both or neither | `lib update` renews every lock the project has, for the packages it moved |
| Held back | A new right, anything else that differs, or a program that does not compile. The reply names it under `locks` |
| Review step | A user no longer has to run `kscript lock` after `lib update`. Decided by the coordinator on 26 December |

## Check

`cargo test --test it library_updates`. A command that is killed between the two writes leaves one new and one old lock: the old one is refused, and `kscript lock` writes it.
