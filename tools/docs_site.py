"""Build the native documentation web root from repository Markdown."""
import argparse
from dataclasses import dataclass
from html import escape
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import quote, unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
REPO = "https://github.com/orimovo/kscript-lang"
GROUPS = {
    "Get started": {"": "Overview", "install": "Install KScript", "guide": "Your first application",
                    "scaffolding": "Projects and generators"},
    "Language and tools": {"language": "Language and calls", "native-types": "Native types",
                           "packages": "Packages and web", "security": "Security", "llm": "Editors and agents"},
    "Project": {"status": "Development status", "compiler": "Compiler and platforms",
                "roadmap": "Roadmap", "ci-cd": "CI/CD"},
    "Performance": {"performance": "Measurement guide"},
}


def read(path):
    if path.is_symlink():
        raise ValueError(f"Unexpected symbolic link: {path}")
    return path.read_text(encoding="utf-8")


def checked_file(root, path):
    resolved = path.resolve()
    if not resolved.is_relative_to(root) or not resolved.is_file():
        raise ValueError(f"Missing or outside the repository: {path}")
    return resolved


def link(root, path, url, routes, ref):
    parts = urlsplit(url)
    if parts.scheme in ("https", "http") and parts.hostname:
        return url
    if parts.scheme or parts.netloc or url.startswith("/") or "\\" in url or parts.query:
        raise ValueError(f"{path}: invalid link {url}")
    target = checked_file(root, path.parent / unquote(parts.path) if parts.path else path)
    destination = routes.get(target) or f"{REPO}/blob/{ref}/{quote(target.relative_to(root).as_posix())}"
    return destination + ("#" + parts.fragment if parts.fragment else "")


SYNTAX = re.compile(
    r'(?P<str>"(?:[^"\\\n]|\\.)*"|\'(?:[^\'\\\n]|\\.)*\')|(?P<com>//[^\n]*)|'
    r'(?P<kw>\b(?:echo|let|var|const|type|with|fn|if|else|for|in|return|true|false|null|import)\b)|'
    r'(?P<num>\b(?:[A-Z]{3})?[0-9]+(?:\.[0-9]+)?\b)|(?P<cmd>\b\w+(?=\())'
)


def example(code, language):
    # Only trusted token class names enter the markup. The source is always text.
    body = escape(code)
    if language == "kscript":
        body = SYNTAX.sub(lambda m: f'<span class="hl-{m.lastgroup}">{m[0]}</span>', escape(code, quote=False))
    name = {"sh": "Shell", "kscript": "KScript", "powershell": "PowerShell"}.get(language, language)
    return (f'<div class="code"><div class="code-bar"><span class="code-lang">{escape(name or "Text")}</span>'
            '<span class="code-actions"><button type="button" class="link copy" title="Copy to the clipboard">'
            'Copy</button></span></div>'
            f'<pre tabindex="0"><code>{body.rstrip(chr(10))}</code></pre></div>')


# Present the chapters' simple Mermaid flowcharts as responsive decision lists.
# Keep the complete source available, including any future unsupported syntax.
NODE = r'(\w+)(?:\[([^\]]+)\]|\{([^}]+)\})?'
EDGE = re.compile(NODE + r'\s+(?:-- (\w+) )?-->(?:\|(\w+)\|)?\s+' + NODE)


def flowchart(code, source):
    lines = code.strip().splitlines()
    if not lines or lines[0] not in ("flowchart LR", "flowchart TD"):
        return source
    labels, steps = {}, {}
    for line in lines[1:]:
        match = EDGE.fullmatch(line.strip())
        if not match:
            return source
        start, a, b, condition, alternative, end, c, d = match.groups()
        for key, label in ((start, a or b), (end, c or d)):
            if label:
                labels[key] = escape(label.strip('"'))
        steps.setdefault(start, []).append((condition or alternative or "", end))
    rows = []
    for start, outcomes in steps.items():
        choices = "".join(f'<dd><b>{condition} →</b> {labels.get(end, end)}</dd>'
                          for condition, end in outcomes)
        rows.append(f'<div><dt>{labels.get(start, start)}</dt>{choices}</div>')
    return ('<div class="flow"><dl>' + "".join(rows) + '</dl>'
            '<details><summary>Diagram source</summary>' + source + '</details></div>')


def fence(tokens, index, options, env):
    token = tokens[index]
    source = example(token.content, token.info.strip())
    return flowchart(token.content, source) if token.info.strip() == "mermaid" else source


@dataclass
class Chapter:
    title: str
    url: str
    source: str
    body: str
    sections: list


def chapter(root, path, routes, ref):
    from markdown_it import MarkdownIt

    text = read(path)
    if path == root / "README.md":
        # The GitHub header contains remote badges and duplicate navigation.
        body = text.partition("\n---\n")[2]
        if not body:
            raise ValueError(f"{path}: separate the GitHub header from the introductory text")
        text = "# Getting started\n\n" + body
    md = MarkdownIt("commonmark", {"html": False}).enable("table")
    md.renderer.rules["fence"] = fence
    tokens = md.parse(text)
    ids, sections = set(), []
    for index, token in enumerate(tokens):
        if token.type in ("th_open", "td_open"):
            align = token.attrs.pop("style", "")
            if align in ("text-align:right", "text-align:center"):
                token.attrSet("class", align.split(":")[1])
        if token.type == "inline":
            for child in token.children:
                if child.type == "link_open":
                    child.attrSet("href", link(root, path, child.attrGet("href"), routes, ref))
                if child.type == "image":
                    raise ValueError(f"{path}: use the site's reviewed local assets")
            content = "".join(t.content for t in token.children)
            if index and tokens[index - 1].type == "heading_open":
                heading = tokens[index - 1]
                slug = re.sub(r"[^\w -]", "", content.lower()).replace(" ", "-") or "section"
                anchor, suffix = slug, 0
                while anchor in ids:
                    suffix += 1
                    anchor = f"{slug}-{suffix}"
                ids.add(anchor)
                heading.attrSet("id", anchor)
                sections.append(dict(heading=content, url=routes[path] + "#" + anchor, text="", level=heading.tag))
            elif sections:
                sections[-1]["text"] += content + " "
        elif token.type in ("fence", "code_block") and sections:
            sections[-1]["text"] += token.content + " "
    if not sections or sections[0]["level"] != "h1" or any(s["level"] == "h1" for s in sections[1:]):
        raise ValueError(f"{path}: expected one top-level heading")
    body = md.renderer.render(tokens, md.options, {})
    body = body.replace("<table>", '<div class="table"><table>').replace("</table>", "</table></div>")
    source = f"{REPO}/blob/{ref}/{quote(path.relative_to(root).as_posix())}"
    return Chapter(sections[0]["heading"], routes[path], source, body, sections)


def grouped(chapters):
    groups = {group: labels.copy() for group, labels in GROUPS.items()}
    for key in sorted(chapters, reverse=True):
        if key.startswith("performance-"):
            groups["Performance"][key] = "Report · " + key.removeprefix("performance-")
        elif not any(key in labels for labels in groups.values()):
            groups.setdefault("More guides", {})[key] = chapters[key].title
    return groups


def row(*columns):
    # The contents are data, never interpolated into a KScript source file.
    if any("\n" in column or "\t" in column or "\r" in column for column in columns):
        raise ValueError("Unexpected control character in heading or page path")
    return "\t".join(columns)


def stage(root, project):
    cli = Path(os.environ.get("KSCRIPT_CLI", root / "target/debug/kscript")).resolve()
    # CI reads the verified catalogue that catalogue.json pins. A local
    # kscript-libraries checkout still works through KSCRIPT_LIBRARIES.
    catalogue = os.environ.get("KSCRIPT_CATALOG")
    files = None
    if catalogue and "KSCRIPT_LIBRARIES" not in os.environ:
        files = json.loads(Path(catalogue).read_bytes())["files"]
    libraries = Path(os.environ.get("KSCRIPT_LIBRARIES", root.parent / "kscript-libraries/libraries")).resolve()
    # The graph lock checks the staged site and the exact upstream module bytes.
    for name in ("kscript.json", "kscript.lock", "main.kscript"):
        shutil.copyfile(checked_file(root, root / "site" / name), project / name)
    (project / "_components").mkdir()
    for path in (root / "site/_components").glob("*.kscript"):
        shutil.copyfile(checked_file(root, path), project / "_components" / path.name)
    for package in ("kscript-html", "kscript-io"):
        for name in ("kscript.json", "src/index.kscript"):
            path = project / package / name
            path.parent.mkdir(exist_ok=True, parents=True)
            if files is not None:
                # Keep the original bytes. The site lock hashes them.
                path.write_bytes(files[f"{package}/{name}"].encode("utf-8"))
            else:
                shutil.copyfile(checked_file(libraries, libraries / package / name), path)
    return cli


def refresh_lock(root):
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        cli = stage(root, project)
        subprocess.run([cli, "lock", "main.kscript"], cwd=project, check=True, timeout=90)
        shutil.copyfile(project / "kscript.lock", root / "site/kscript.lock")


def render_pages(root, files, chapters, version, assets):
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        cli = stage(root, project)
        source, output = project / "input", project / "output"
        source.mkdir()
        output.mkdir()
        (source / "edition.txt").write_bytes((version or "Preview").encode())
        (source / "assets.txt").write_bytes(assets.encode())
        pages, entries = [], []
        for group, items in grouped(chapters).items():
            for key, label in items.items():
                page = chapters[key]
                index = len(pages)
                (source / f"{index}.html").write_bytes(page.body.encode())
                headings = [
                    row("l" + section["level"][1], "#" + section["url"].split("#")[1], section["heading"])
                    for section in page.sections if section["level"] in ("h2", "h3")
                ]
                (source / f"{index}.tsv").write_bytes("\n".join(headings).encode())
                pages.append(row(page.url, group, label, page.title, page.source))
                entries.append(page.url)
        (source / "pages.tsv").write_bytes("\n".join(pages).encode())
        result = subprocess.run(
            [cli, "run", "main.kscript", "--read", "input", "--write", "output", "--locked"],
            cwd=project, capture_output=True, text=True, timeout=90,
        )
        if result.returncode:
            raise ValueError(f"KScript site failed: {result.stdout} {result.stderr}")
        for index, url in enumerate(entries):
            files[url] = (output / f"{index}.html").read_bytes()
        if not version:
            files["/"] = (output / "index.html").read_bytes()
            files["/404.html"] = (output / "404.html").read_bytes()


def render(files, root, version=None):
    docs = f"/docs/{version}/" if version else "/docs/"
    assets = (docs if version else "/") + "assets/"
    ref = f"v{version}" if version else "main"
    directory = root / "site/assets"
    for path in sorted(directory.rglob("*")):
        if path.is_symlink() or path.name.startswith("."):
            raise ValueError(f"Unexpected site asset: {path}")
        if path.is_dir():
            continue
        if path.suffix not in {".css", ".js", ".svg", ".txt", ".woff2", ".png", ".webp"}:
            raise ValueError(f"Unexpected site asset: {path}")
        name = path.relative_to(directory).as_posix()
        if version and name.startswith(("art/", "badge/", "site.", "orimovo.")):
            continue
        data = checked_file(root, path).read_bytes()
        if version and path.suffix == ".css":
            data = data.replace(b"/assets/fonts/", (assets + "fonts/").encode())
        files[assets + name] = data

    paths = {"": root / "README.md"}
    for path in sorted((root / "docs").rglob("*.md")):
        key = path.relative_to(root / "docs").with_suffix("").as_posix()
        if (not re.fullmatch(r"[a-z][a-z0-9.-]*(?:/[a-z][a-z0-9.-]*)*", key)
                or key.split("/")[0] in ("latest", "assets")):
            raise ValueError(f"Unsafe or reserved chapter path: {key}")
        checked_file(root, path)
        paths[key] = path
    routes = {path: docs + (key + "/" if key else "") for key, path in paths.items()}
    chapters = {key: chapter(root, path, routes, ref) for key, path in paths.items()}
    render_pages(root, files, chapters, version, assets)
    search = [
        dict(section, title=chapters[key].title, label=label)
        for items in grouped(chapters).values() for key, label in items.items()
        for section in chapters[key].sections
    ]
    files[assets + "search.json"] = json.dumps(search, ensure_ascii=False, separators=(",", ":")).encode()


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.urls = set(), set()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                if value in self.ids:
                    raise ValueError(f"Duplicate HTML id: {value}")
                self.ids.add(value)
            if key in ("href", "src", "data-index"):
                self.urls.add(value)


def validate(files):
    pages = {}
    for url, data in files.items():
        if url.endswith(".css"):
            for font in re.findall(r"url\((/[^)]+)\)", data.decode()):
                if font not in files:
                    raise ValueError(f"{url}: missing asset {font}")
        if url.endswith(("/", ".html")):
            pages[url] = Links()
            pages[url].feed(data.decode())
    for url, page in pages.items():
        for target in page.urls:
            parts = urlsplit(target)
            if parts.scheme in ("https", "http") and parts.hostname:
                continue
            dest = parts.path or url
            if parts.scheme or parts.netloc or dest not in files or (
                    parts.fragment and (dest not in pages or unquote(parts.fragment) not in pages[dest].ids)):
                raise ValueError(f"{url}: broken link {target}")


def build(root=ROOT, version=None):
    if version and not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a numeric X.Y.Z version")
    files = {}
    render(files, root)
    if version:
        render(files, root, version)
    validate(files)
    return files


def write(files, target):
    # Only replace this tool's own generated directory, after all checks succeed.
    output = target / "site"
    if target.is_symlink() or output.is_symlink() or (output.exists() and not (output / "assets/search.json").is_file()):
        raise ValueError(f"Refusing to replace unmanaged output: {output}")
    target.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=target) as temp:
        staging = Path(temp) / "new"
        for url, data in files.items():
            path = staging / url[1:]
            if url.endswith("/"):
                path /= "index.html"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        # Keep the backup outside the disposable staging tree until the new
        # site is in place. Leave it intact if restoring the old site fails.
        backup = target / "site.previous"
        if backup.exists() or backup.is_symlink():
            raise ValueError(f"Recover the previous site before rebuilding: {backup}")
        had_site = output.exists()
        if had_site:
            output.rename(backup)
        try:
            staging.rename(output)
        except OSError:
            if had_site and not output.exists() and not output.is_symlink():
                backup.rename(output)
            raise
        if had_site:
            backup.rename(Path(temp) / "previous")
    print(f"Verified and wrote {len(files)} files to {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="Also stage a release snapshot at /docs/X.Y.Z/")
    parser.add_argument("--refresh-lock", action="store_true", help="Update the reviewed site graph before building")
    args = parser.parse_args()
    try:
        if args.refresh_lock:
            refresh_lock(ROOT)
        write(build(version=args.version), ROOT / "target")
    except ModuleNotFoundError:
        sys.exit("Install the pinned dependencies from site/requirements.txt first")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
