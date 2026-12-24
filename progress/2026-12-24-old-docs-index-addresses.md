# The old docs' two index addresses

- A local run compared every page of kscript.orimovo.co.uk with the native site. `/docs/guide.html` and `/docs/reference.html` answered 404.
- `site/nginx/nginx.conf` now sends them to `/docs/guide/` and `/docs/reference/`.
- Check: `python3 -B tools/test_site_nginx.py`.
