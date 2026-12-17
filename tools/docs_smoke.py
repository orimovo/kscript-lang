"""Smoke-test and link-check a deployed documentation site.

  KSCRIPT_DOCS_DOMAIN=docs.example.org python3 -B tools/docs_smoke.py

The only input is the domain, read from the environment. It fails with a code
when the variable is missing or invalid and makes no request first. Tests may
pass `--base http://127.0.0.1:PORT`. Plain HTTP is accepted for loopback only.
"""
import argparse
from html.parser import HTMLParser
import json
import os
import re
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import urljoin, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

MAX_PAGES = 3000
MAX_BYTES = 8 * 1024 * 1024
LABEL = re.compile(r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?")


class Failure(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.found = []

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if value and ((tag in {"a", "link"} and key == "href") or (tag in {"img", "script", "source"} and key == "src")):
                self.found.append(value)


class Straight(HTTPRedirectHandler):
    """Never follow a redirect, so a page cannot lead the check to another host."""

    def redirect_request(self, *args, **kwargs):
        return None


def base_from(environ, explicit=None):
    if explicit:
        parts = urlsplit(explicit)
        if parts.scheme not in {"http", "https"} or (parts.scheme == "http" and parts.hostname not in {"127.0.0.1", "::1", "localhost"}):
            raise Failure("KS_DOCS_SMOKE_BASE")
        return f"{parts.scheme}://{parts.netloc}"
    domain = environ.get("KSCRIPT_DOCS_DOMAIN", "")
    if not domain:
        raise Failure("KS_DOCS_ENV_MISSING")
    if len(domain) > 253 or not all(LABEL.fullmatch(p) for p in domain.split(".")) or "." not in domain:
        raise Failure("KS_DOCS_ENV_INVALID")
    return f"https://{domain}"


def get(opener, url):
    request = Request(url, headers={"User-Agent": "kscript-docs-smoke"})
    try:
        with opener.open(request, timeout=20) as response:
            return response.status, response.read(MAX_BYTES + 1), response.headers.get("Content-Type", "")
    except HTTPError as error:
        with error:
            return error.code, error.read(MAX_BYTES + 1), error.headers.get("Content-Type", "")
    except (URLError, OSError):
        raise Failure("KS_DOCS_SMOKE_UNREACHABLE")


def smoke(base, fetch=None, environ=None):
    opener = build_opener(Straight)
    fetch = fetch or (lambda path: get(opener, base + path))
    for path in ("/", "/docs/", "/404.html", "/docs/assets/search.json", "/docs/versions.json"):
        status, body, _ = fetch(path)
        if status != 200 or not body or len(body) > MAX_BYTES:
            raise Failure("KS_DOCS_SMOKE_PAGE")
    status, body, kind = fetch("/docs/assets/search.json")
    try:
        entries = json.loads(body)
    except ValueError:
        raise Failure("KS_DOCS_SMOKE_SEARCH")
    if not isinstance(entries, list) or not entries:
        raise Failure("KS_DOCS_SMOKE_SEARCH")
    # The image that answers is the one just deployed.
    build = environ.get("KSCRIPT_DOCS_BUILD", "") if environ is not None else ""
    if build:
        status, body, _ = fetch("/build-id.txt")
        if status != 200 or body.decode("utf-8", "replace").strip() != build:
            raise Failure("KS_DOCS_SMOKE_BUILD")
    # An unknown path is a real 404 that serves the site's own error page.
    status, body, _ = fetch("/no-such-page-" + "x" * 8 + "/")
    _, page, _ = fetch("/404.html")
    if status != 404 or body != page:
        raise Failure("KS_DOCS_SMOKE_404")
    # A directory has no listing, and a file is not served from outside the web root.
    for path in ("/assets/", "/../etc/passwd", "/%2e%2e/etc/passwd"):
        status, body, _ = fetch(path)
        if (status == 200 and b"Index of" in body[:2000]) or b"root:" in body[:2000]:
            raise Failure("KS_DOCS_SMOKE_EXPOSURE")


def links(base, fetch=None):
    """Every same-site page, stylesheet, script and image reachable from `/` and `/docs/` answers 200."""
    opener = build_opener(Straight)
    fetch = fetch or (lambda path: get(opener, base + path))
    seen, queue = set(), ["/", "/docs/"]
    while queue:
        path = queue.pop()
        if path in seen:
            continue
        seen.add(path)
        if len(seen) > MAX_PAGES:
            raise Failure("KS_DOCS_LINKS_LIMIT")
        status, body, kind = fetch(path)
        if status != 200:
            raise Failure("KS_DOCS_LINKS_BROKEN")
        if "html" not in kind:
            continue
        parser = Links()
        parser.feed(body.decode("utf-8", "replace"))
        for target in parser.found:
            joined = urlsplit(urljoin(base + path, target))
            if joined.scheme in {"http", "https"} and f"{joined.scheme}://{joined.netloc}" != base:
                continue
            if joined.scheme not in {"http", "https", ""}:
                continue
            queue.append(joined.path or "/")
    return len(seen)


def main(argv, environ, out=sys.stdout):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="Loopback or HTTPS base URL, for tests")
    args = parser.parse_args(argv)
    try:
        base = base_from(environ, args.base)
        smoke(base, environ=environ)
        count = links(base)
    except Failure as error:
        print(json.dumps({"diagnostics": [{"code": error.code}], "schemaVersion": 1}), file=sys.stderr)
        return 2
    print(json.dumps({"result": {"pages": count}, "schemaVersion": 1}), file=out)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:], dict(os.environ)))
