# The site's locks for catalog/1023.4

kscript/markdown 0.1.0-rc.13 needs kscript/convert, which needs kscript/csv. The site declares and stages both, and `site/kscript.lock` and the deploy lock are renewed (kscript/server 0.6.1).

Checked on macOS: `tools/test_docs_site.py`, `tools/test_site_deploy.py`, a site build, `tools/starter_upgrade.py`.
