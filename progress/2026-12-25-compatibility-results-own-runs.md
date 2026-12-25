# Catalogue compatibility results act on this repository's runs only

`compatibility-publish.yml` has write rights for one issue and for the raise PR.
Its first job now also asks that the run it reacts to is from this repository,
and the other two jobs need that job.

Checked: `python3 -B tools/check.py`. Not checked: a run from another
repository, which would need a fork.
