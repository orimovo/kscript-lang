# Site deploy needs the developer CLI

- `kscript deploy` is a package command, which only an `ide` build runs. The site job and the deploy job built without it.
- Hidden until catalog/476.1: the earlier `kscript/server` could not deploy the site, so the test was skipped.
- Check: `tools/test_site_deploy.py` with an `ide` build and catalog/476.1: 6 pass.
