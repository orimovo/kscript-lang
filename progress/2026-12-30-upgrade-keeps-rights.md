# The starter upgrade check compares the listed rights

`tools/starter_upgrade.py --signed` gives the released `kscript` its signed list of rights and takes a new build that has the publisher key, so a project of the last release has to keep its rights after the update. CI builds that way, except for a fork, which gets no variables.

```sh
python3 -B -m unittest discover -s tools -p test_starter_upgrade.py
python3 -B tools/starter_upgrade.py --new target/debug/kscript
```

Run here: both, and `--signed` with a build without the key, which refuses. The signed comparison itself runs only in CI, which has the key.
