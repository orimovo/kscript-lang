# The first signed library catalogue

`catalogue.json` names `catalog/560.1`, the first release that its publisher signed.

- `site/examples/stars.kscript` uses `client.get(url)` and no `User-Agent` header of its own. kscript-services adds one to every request (kscript-libraries 161).
- The stand-in of `tools/test_site_samples.py` answers calls that only read, because `client.get` makes such a call.
- `site/kscript.lock` stays the same: the four libraries of the site did not change since `catalog/542.1`.

Checked: `tools/test_site_samples.py` and `tools/test_docs_site.py` with `catalog/560.1`, and the example against the real GitHub API with the kscript-services of that release's commit.
