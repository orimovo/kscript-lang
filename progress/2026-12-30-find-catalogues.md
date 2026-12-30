# Catalogue releases are found among any number of others

kscript-libraries will publish a release for each package version. Cut release, the compatibility run and the catalogue watch read only the newest 100 releases, so a catalogue could fall out of their sight. They now read every page and keep the published `catalog/` tags.

```sh
python3 -B -m unittest discover -s tools -p test_catalogue_watch.py
```

Run here: the command, and the call against the real releases, which answered with the catalogue tags. Not run: the three workflows on GitHub. Limit: the number of requests grows by one for each 100 releases.
