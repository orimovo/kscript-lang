# The starter upgrade check compares the listed rights

`tools/starter_upgrade.py --signed` gives the released `kscript` its signed list of rights and takes a new build that has the publisher key, so a project of the last release has to keep its rights after the update. CI builds that way, except for a fork, which gets no variables.

```sh
python3 -B -m unittest discover -s tools -p test_starter_upgrade.py
python3 -B tools/starter_upgrade.py --new target/debug/kscript
```

Run here with a build that has the public key: the signed comparison passes, every `listedRights` of `tree --why` before the update is there after it, two starters have one, and without the list beside the new build exactly those two fail. The new build is put in a folder with what an installation has beside it, because `--verify-libraries` also reads the editor extension there.
