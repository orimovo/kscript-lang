"""Find the words in an exported docs tree, and put translations back.

  python3 -B tools/docs_pieces.py pieces DOCS_DIR --output pieces.json
  python3 -B tools/docs_pieces.py apply  DOCS_DIR --locales DIR --langs fr,de --output OUT [--report FILE]

`pieces` lists every piece of text the docs show, as `{kind, source, groups}`
for tools/docs_translate.py. A piece is a paragraph, a heading, a table cell
(kind `html`, with its inline markup) or an attribute or search-index string
(kind `text`). Code, scripts and styles are never listed. A piece is keyed by the
SHA-256 of its language, kind and English, as `locales/<lang>/<group>.json` have
always been, and a group is a page's first two path parts (`guide-errors`).

`apply` writes a full copy of the tree to OUT/<lang>/ with every piece that has
a translation replaced. A piece with none stays English, and the keys that are
missing are counted per language on stdout and listed in --report: never silent.
Only text a translation passed docs_translate's checks for is ever inserted.
"""
import argparse
import base64
from html import escape
from html.parser import HTMLParser
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import zipfile

import docs_translate

OPAQUE = {"script", "style", "pre", "code", "kbd", "samp", "var", "svg", "math", "template", "textarea", "noscript"}
INLINE = {"a", "abbr", "b", "bdi", "bdo", "br", "cite", "code", "data", "del", "dfn", "em", "i", "img", "ins", "kbd",
          "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var", "wbr"}
VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"}
SKIP_CLASSES = {"lang-menu", "code-bar", "rel-earlier", "run-editor", "ide-status"}  # rel-earlier: the C# release notes stay English. The last two are code
ATTRIBUTES = ("title", "alt", "aria-label", "placeholder")
META = {"description", "og:title", "og:description", "twitter:title", "twitter:description"}
SEARCH_FIELDS = ("heading", "label", "title", "text")
VERSION_DIR = re.compile(r"^\d+\.\d+\.\d+$")
CODE = re.compile(r"<(code|kbd|samp|var)\b[^>]*>[\s\S]*?</\1>", re.I)
ANY_TAG = re.compile(r"<[^>]+>")
ENTITY = re.compile(r"&[a-z]+;|&#\d+;", re.I)
LETTERS = re.compile(r"[^\W\d_]{2,}")
ATTRIBUTE = re.compile(r"""([^\s"'<>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?""")


def has_words(html):
    return bool(LETTERS.search(ENTITY.sub(" ", ANY_TAG.sub(" ", CODE.sub(" ", html)))))


def key(lang, kind, source):
    digest = hashlib.sha256(f"{lang}\0{kind}\0{source}".encode()).digest()
    return base64.b64encode(digest).decode().replace("+", "-").replace("/", "_").rstrip("=")[:22]


# ---- A tree that writes back exactly what it read -----------------------------------------------------------

class Node:
    parent = None


class Text(Node):
    def __init__(self, raw):
        self.raw = raw

    def out(self, parts):
        parts.append(self.raw)


class Element(Node):
    def __init__(self, name, raw):
        self.name, self.raw, self.children, self.end = name, raw, [], None

    def out(self, parts):
        parts.append(self.raw)
        for child in self.children:
            child.out(parts)
        if self.end:
            parts.append(self.end)

    def attrs(self):
        found = {}
        for m in ATTRIBUTE.finditer(self.raw[1 + len(self.name):]):
            value = next((g for g in m.groups()[1:] if g is not None), "")
            found.setdefault(m.group(1).lower(), value)
        return found

    def classes(self):
        return set(self.attrs().get("class", "").split())


class Builder(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=False)
        self.root = Element("#root", "")
        self.stack = [self.root]

    def add(self, node):
        node.parent = self.stack[-1]
        self.stack[-1].children.append(node)

    def handle_starttag(self, tag, attrs):
        element = Element(tag, self.get_starttag_text())
        self.add(element)
        if tag not in VOID:
            self.stack.append(element)

    def handle_startendtag(self, tag, attrs):
        self.add(Element(tag, self.get_starttag_text()))

    def handle_endtag(self, tag):
        for i in range(len(self.stack) - 1, 0, -1):
            if self.stack[i].name == tag:
                self.stack[i].end = f"</{tag}>"
                del self.stack[i:]
                return
        self.add(Text(f"</{tag}>"))

    def handle_data(self, data):
        self.add(Text(data))

    def handle_entityref(self, name):
        self.add(Text(f"&{name};"))

    def handle_charref(self, name):
        self.add(Text(f"&#{name};"))

    def handle_comment(self, data):
        self.add(Text(f"<!--{data}-->"))

    def handle_decl(self, decl):
        self.add(Text(f"<!{decl}>"))

    def handle_pi(self, data):
        self.add(Text(f"<?{data}>"))

    def unknown_decl(self, data):
        self.add(Text(f"<![{data}]>"))


def parse(html):
    builder = Builder()
    builder.feed(html)
    builder.close()
    return builder.root


def serialize(node):
    parts = []
    for child in node.children:
        child.out(parts)
    return "".join(parts)


# ---- The pieces -------------------------------------------------------------------------------------------------

def is_inline(node):
    return isinstance(node, Text) or (node.name in INLINE and all(is_inline(c) for c in node.children))


class Unit:
    def __init__(self, kind, source, setter):
        self.kind, self.source, self.set = kind, source, setter


def attribute_setter(element, name, source):
    def setter(translation):
        pattern = re.compile(r"(\s" + re.escape(name) + r"""\s*=\s*)(["'])""" + re.escape(source) + r"\2", re.I)
        element.raw = pattern.sub(lambda m: f"{m.group(1)}\"{translation}\"", element.raw, count=1)
    return setter


def units(root):
    found = []
    visit(root, found)
    return found


def visit(element, found):
    if element.name in OPAQUE or element.classes() & SKIP_CLASSES:
        return
    if element.name != "#root":
        attrs = element.attrs()
        for name in ATTRIBUTES:
            value = attrs.get(name)
            if value and has_words(value):
                found.append(Unit("text", value, attribute_setter(element, name, value)))
        if element.name == "meta" and (attrs.get("name") or attrs.get("property") or "").lower() in META:
            value = attrs.get("content")
            if value and has_words(value):
                found.append(Unit("text", value, attribute_setter(element, "content", value)))
    run = []

    def flush():
        if run:
            nodes = list(run)
            html = serialize(type("Fragment", (), {"children": nodes})())
            core = html.strip()
            lead, tail = html[:len(html) - len(html.lstrip())], html[len(html.rstrip()):]
            if core and has_words(core):
                found.append(Unit("html", core, replace_run(nodes, lead, tail)))
        run.clear()

    for child in list(element.children):
        if is_inline(child):
            run.append(child)
        else:
            flush()
            visit(child, found)
    flush()


def replace_run(nodes, lead, tail):
    def setter(translation):
        replacement = parse(lead + translation + tail).children
        parent = nodes[0].parent
        at = next(i for i, n in enumerate(parent.children) if n is nodes[0])
        parent.children[at:at + len(nodes)] = replacement
        for node in replacement:
            node.parent = parent
    return setter


def group_of(relative):
    parts = [p for p in Path(relative).with_suffix("").parts if p != "index"]
    name = "-".join(parts[:2]) or "index"
    return re.sub(r"[^a-z0-9-]+", "-", name.lower()).strip("-")[:80] or "index"


def current_pages(root):
    """The pages of the current docs, not the archived releases beneath it."""
    for path in sorted(Path(root).rglob("*.html")):
        relative = path.relative_to(root)
        if not path.is_symlink() and not VERSION_DIR.match(relative.parts[0]):
            yield path, relative


def site_pages(root):
    """The site's own pages (home, error, download...), not the docs, assets, archives or translated copies."""
    root = Path(root)
    for path in sorted(root.rglob("*.html")):
        relative = path.relative_to(root)
        top = relative.parts[0]
        if (path.is_symlink() or len(relative.parts) > 2 or top in ("docs", "assets") or top in LANGUAGE_NAMES
                or VERSION_DIR.match(top)):
            continue
        yield path, relative


def search_texts(path):
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    if not isinstance(data, list):
        return []
    return [(entry, name) for entry in data if isinstance(entry, dict) for name in SEARCH_FIELDS if isinstance(entry.get(name), str)]


def collect(root, site=False):
    """{(kind, source): set of groups}. Search text has no group. `site` reads the site's own pages."""
    pieces = {}
    for path, relative in (site_pages(root) if site else current_pages(root)):
        group = "site-" + group_of(relative) if site else group_of(relative)
        for unit in units(parse(path.read_text(encoding="utf-8"))):
            pieces.setdefault((unit.kind, unit.source), set()).add(group)
    index = Path(root) / "assets/search.json"
    for entry, name in ([] if site else search_texts(index)):
        if has_words(entry[name]):
            pieces.setdefault(("text", entry[name]), set())
    return pieces


def pieces_command(args):
    pieces = collect(Path(args.docs))
    for kind_source, groups in (collect(Path(args.site), site=True) if args.site else {}).items():
        pieces.setdefault(kind_source, set()).update(groups)
    rows = [{"kind": kind, "source": source, "groups": sorted(groups)} for (kind, source), groups in sorted(pieces.items())]
    Path(args.output).parent.mkdir(parents=True, exist_ok=True)
    Path(args.output).write_text(json.dumps(rows, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({"pieces": len(rows)}))
    return 0


# ---- Putting translations back ----------------------------------------------------------------------------------

def load_locales(folder, lang):
    found = {}
    for path in sorted((Path(folder) / lang).glob("*.json")) if (Path(folder) / lang).is_dir() else []:
        if path.stat().st_size > 8 * 1024 * 1024:
            raise ValueError(f"Translation file too large: {path}")
        data = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(data, dict) or not all(isinstance(v, str) for v in data.values()):
            raise ValueError(f"Not a translation file: {path}")
        found.update(data)
    return found


def tag_signature(html):
    return sorted(ANY_TAG.findall(html))


CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
OPEN_CLOSE = re.compile(r"<(/?)([a-zA-Z][\w-]*)\b[^>]*?(/?)>")


def nested(html):
    """Every opening tag is closed in order, so a stored value cannot swap or split a link or code span."""
    stack = []
    for closing, name, selfclosing in OPEN_CLOSE.findall(html):
        name = name.lower()
        if selfclosing or name in ("br", "img", "wbr", "hr"):
            continue
        if not closing:
            stack.append(name)
        elif not stack or stack.pop() != name:
            return False
    return not stack


def safe(kind, source, value):
    """A stored translation is inserted only if it keeps the source's markup and code, and adds nothing.
    Files can come from an earlier run, so they are checked again here."""
    if not isinstance(value, str) or not value.strip():
        return False
    if len(value) > 4 * len(source) + 200 or CONTROL.search(value):
        return False
    words = ANY_TAG.sub("", value)
    if kind == "html":
        return (tag_signature(value) == tag_signature(source) and "<" not in words and nested(value)
                and sorted(m.group(0) for m in CODE.finditer(value)) == sorted(m.group(0) for m in CODE.finditer(source)))
    return not re.search(r"[<>]", value) and not docs_translate.UNSAFE.search(value) or value == source


def translate_tree(root, out, lang, have, missing, total=None):
    total = set() if total is None else total
    shutil.copytree(root, out, ignore=shutil.ignore_patterns(*[p.name for p in Path(root).iterdir() if VERSION_DIR.match(p.name)]), symlinks=True)
    for path, relative in current_pages(root):
        tree = parse(path.read_text(encoding="utf-8"))
        for unit in reversed(units(tree)):
            k = key(lang, unit.kind, unit.source)
            total.add(k)
            if k in have and safe(unit.kind, unit.source, have[k]):
                unit.set(have[k])
            else:
                missing.add(k)
        text = serialize(tree)
        text = re.sub(r"(<html\b[^>]*\blang=)([\"'])[^\"']*\2", lambda m: f'{m.group(1)}"{lang}"', text, count=1)
        (out / relative).write_text(text, encoding="utf-8")
    index = out / "assets/search.json"
    if index.is_file():
        try:
            data = json.loads(index.read_text(encoding="utf-8"))
        except ValueError:
            return
        for entry in data if isinstance(data, list) else []:
            for name in SEARCH_FIELDS if isinstance(entry, dict) else ():
                if isinstance(entry.get(name), str) and has_words(entry[name]):
                    k = key(lang, "text", entry[name])
                    total.add(k)
                    if k in have and safe("text", entry[name], have[k]):
                        entry[name] = have[k]
                    else:
                        missing.add(k)
        index.write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")


# The switcher's order, each language's own name and its word for "Language" (from the original KScript site's
# lib/i18n.kscript and locales/<code>.json, https://github.com/orimovo/kscript/tree/6b94f615/site).
LANGUAGE_NAMES = {
    "en": ("English", "Language"), "es": ("Español", "Idioma"), "zh-CN": ("简体中文", "语言"), "fr": ("Français", "Langue"),
    "de": ("Deutsch", "Sprache"), "pt-BR": ("Português (Brasil)", "Idioma"), "it": ("Italiano", "Lingua"),
    "ja": ("日本語", "言語"), "ru": ("Русский", "Язык"), "ko": ("한국어", "언어"),
}
GLOBE = ('<svg class="lang-globe" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" />'
         '<path d="M3 12h18M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3Z" /></svg>')
CHEVRON = '<svg class="lang-chevron" viewBox="0 0 16 16" aria-hidden="true"><path d="m4 6 4 4 4-4" /></svg>'


def menu_html(relative, current, offered):
    """The header's language menu for one page, with links relative to that page. `current` is None for English."""
    here = Path(relative)
    directory = "/".join(here.parent.parts)
    leaf = (directory + "/" if directory else "") if here.name == "index.html" else (directory + "/" if directory else "") + here.name
    up = "../" * len(here.parent.parts) + ("../" if current else "")
    items = []
    for code in ["en"] + [c for c in LANGUAGE_NAMES if c != "en" and c in offered]:
        target = up + (f"{code}/" if code != "en" else "") + leaf
        items.append(f'<li><a href="{escape(target or "./", quote=True)}" hreflang="{code}" lang="{code}" data-lang="{code}"'
                     + (' aria-current="true"' if code == (current or "en") else "") + f">{LANGUAGE_NAMES[code][0]}</a></li>")
    name, label = LANGUAGE_NAMES[current or "en"]
    code = (current or "en").split("-")[0].upper()
    return (f'<details class="lang-menu"><summary aria-label="{label}: {name}">{GLOBE}<span class="lang-code">{code}</span>{CHEVRON}</summary>'
            f'<div class="lang-panel glass"><p class="lang-head">{label}</p><ul>{"".join(items)}</ul></div></details>')


def add_menu(root, current, offered):
    """Put the language menu at the end of each page's header, once."""
    for path, relative in current_pages(root):
        text = path.read_text(encoding="utf-8")
        if 'class="lang-menu"' in text or "</header>" not in text:
            continue
        text = text.replace("</header>", menu_html(relative, current, offered) + "</header>", 1)
        if "docs-menu.js" not in text and "</body>" in text:
            script = f'<script src="{"../" * len(Path(relative).parent.parts)}assets/docs-menu.js" defer></script>'
            text = text.replace("</body>", script + "</body>", 1)
        path.write_text(text, encoding="utf-8")


def apply_command(args):
    root = Path(args.docs).resolve()
    out_root = Path(args.output).resolve()
    if out_root == root or root in out_root.parents or out_root in root.parents:
        print(json.dumps({"diagnostics": [{"code": "KS_PIECES_OUTPUT"}], "schemaVersion": 1}), file=sys.stderr)
        return 2
    langs = sorted(set(args.langs.split(",")))
    for lang in langs:
        if lang not in LANGUAGE_NAMES or lang == "en":
            print(json.dumps({"diagnostics": [{"code": "KS_PIECES_LANGUAGE"}], "schemaVersion": 1}), file=sys.stderr)
            return 2
    report, summary, coverage, offered = {}, {}, {}, []
    for lang in langs:
        target = out_root / lang
        if target.exists():
            shutil.rmtree(target)
        missing, total = set(), set()
        translate_tree(root, target, lang, load_locales(args.locales, lang), missing, total)
        report[lang] = sorted(missing)
        summary[lang] = len(missing)
        coverage[lang] = round(1 - len(missing) / len(total), 3) if total else 0.0
        if coverage[lang] >= args.min_coverage:
            offered.append(lang)
        else:
            shutil.rmtree(target)  # Mostly English: not offered, so nobody lands on it.
    for lang in offered:
        add_menu(out_root / lang, lang, offered)
    site_report, site_coverage, site_offered = {}, {}, []
    if args.site:
        try:
            site_report, site_coverage, site_offered = apply_site(args, langs, offered)
        except ValueError:
            print(json.dumps({"diagnostics": [{"code": "KS_PIECES_OUTPUT"}], "schemaVersion": 1}), file=sys.stderr)
            return 2
    if args.english:
        shutil.copytree(root, out_root, ignore=shutil.ignore_patterns(*[p.name for p in Path(root).iterdir() if VERSION_DIR.match(p.name)] + list(langs)),
                        symlinks=True, dirs_exist_ok=True)
        add_menu(out_root, None, offered)
    if args.report:
        merged = {lang: sorted(set(report.get(lang, [])) | set(site_report.get(lang, []))) for lang in langs}
        Path(args.report).write_text(json.dumps(merged, indent=1) + "\n", encoding="utf-8")
    result = {"translated": offered, "notOffered": sorted(set(langs) - set(offered)), "coverage": coverage, "missingKeys": summary}
    if args.site:
        result["site"] = {"translated": site_offered, "coverage": site_coverage, "missingKeys": {k: len(v) for k, v in site_report.items()}}
    print(json.dumps(result))
    return 0


SITE_PAGE_ROOTS = ("download", "releases", "benchmarks")
ORIGIN = "https://kscript.orimovo.co.uk"
MENU = re.compile(r'<details class="lang-menu">.*?</details>', re.S)


def site_menu(path, current, offered):
    """The language menu of a site page, with absolute links: /download/ here, /fr/download/ there."""
    items = []
    for code in ["en"] + [c for c in LANGUAGE_NAMES if c != "en" and c in offered]:
        target = (f"/{code}" if code != "en" else "") + path
        items.append(f'<li><a href="{escape(target, quote=True)}" hreflang="{code}" lang="{code}" data-lang="{code}"'
                     + (' aria-current="true"' if code == (current or "en") else "") + f">{LANGUAGE_NAMES[code][0]}</a></li>")
    name, label = LANGUAGE_NAMES[current or "en"]
    code = (current or "en").split("-")[0].upper()
    return (f'<details class="lang-menu"><summary aria-label="{label}: {name}">{GLOBE}<span class="lang-code">{code}</span>{CHEVRON}</summary>'
            f'<div class="lang-panel glass"><p class="lang-head">{label}</p><ul>{"".join(items)}</ul></div></details>')


def alternates(path, offered):
    """The hreflang links of a site page: itself in English and in each offered language."""
    codes = ["en"] + [c for c in LANGUAGE_NAMES if c != "en" and c in offered]
    links = [(code, ("" if code == "en" else f"/{code}") + path) for code in codes] + [("x-default", path)]
    return "".join(f'<link rel="alternate" hreflang="{code}" href="{escape(ORIGIN + target, quote=True)}">' for code, target in links)


def localise_links(text, lang, docs_offered):
    """Keep a reader in their language: site links gain /<lang>, docs links /docs/<lang> when that copy exists."""
    def fix(match):
        url = match.group(2)
        if url.startswith("/docs/") or url == "/docs":
            if lang in docs_offered:
                url = "/docs/" + lang + url[len("/docs"):]
        elif url == "/" or url.startswith(("/#", "/?")) or any(url.startswith(f"/{name}/") or url == f"/{name}" for name in SITE_PAGE_ROOTS):
            url = f"/{lang}" + url
        return f'{match.group(1)}"{url}"'
    return re.sub(r'(<a\b[^>]*?\shref=)"(/[^"/][^"]*|/)"', fix, text)


def site_path(relative):
    here = Path(relative)
    if here.name == "index.html":
        return "/" + "/".join(here.parent.parts) + ("/" if here.parent.parts else "")
    return "/" + here.as_posix()


def apply_site(args, langs, docs_offered):
    """The site's own pages, translated: OUT/<lang>/index.html, OUT/<lang>/download/index.html and so on."""
    if not args.site_output:
        raise ValueError("--site needs --site-output")
    root, out_root = Path(args.site).resolve(), Path(args.site_output).resolve()
    if out_root == root or root in out_root.parents or out_root in root.parents:
        raise ValueError("The site output must be outside the site")
    report, coverage, offered = {}, {}, []
    pages = list(site_pages(root))
    for lang in langs:
        target = out_root / lang
        if target.exists():
            shutil.rmtree(target)
        have, missing, total = load_locales(args.locales, lang), set(), set()
        for path, relative in pages:
            tree = parse(path.read_text(encoding="utf-8"))
            for unit in reversed(units(tree)):
                k = key(lang, unit.kind, unit.source)
                total.add(k)
                if k in have and safe(unit.kind, unit.source, have[k]):
                    unit.set(have[k])
                else:
                    missing.add(k)
            text = serialize(tree)
            text = re.sub(r"(<html\b[^>]*\blang=)([\"'])[^\"']*\2", lambda m: f'{m.group(1)}"{lang}"', text, count=1)
            (target / relative).parent.mkdir(parents=True, exist_ok=True)
            (target / relative).write_text(text, encoding="utf-8")
        report[lang] = sorted(missing)
        coverage[lang] = round(1 - len(missing) / len(total), 3) if total else 0.0
        if coverage[lang] >= args.min_coverage:
            offered.append(lang)
        else:
            shutil.rmtree(target)
    for lang in offered:
        for path, relative in pages:
            page = out_root / lang / relative
            text = localise_links(page.read_text(encoding="utf-8"), lang, docs_offered)
            where = site_path(relative)
            text = MENU.sub(lambda _m: site_menu(where, lang, offered), text, count=1)
            if relative.name != "404.html":
                text = text.replace(f'"{ORIGIN}{where}"', f'"{ORIGIN}/{lang}{where}"')
                text = text.replace("</head>", alternates(where, offered) + "</head>", 1)
            page.write_text(text, encoding="utf-8")
    if args.english:
        for path, relative in pages:
            text = MENU.sub(lambda _m: site_menu(site_path(relative), None, offered), path.read_text(encoding="utf-8"), count=1)
            if offered and relative.name != "404.html":
                text = text.replace("</head>", alternates(site_path(relative), offered) + "</head>", 1)
            (out_root / relative).parent.mkdir(parents=True, exist_ok=True)
            (out_root / relative).write_text(text, encoding="utf-8")
    return report, coverage, offered


SAFE_NAME = re.compile(r"(?:[A-Za-z]{2,3}(?:-[A-Za-z0-9]{2,8})?/[a-z0-9-]{1,80}\.json|denylist\.json|state\.json)")
MAX_UNZIPPED = 64 * 1024 * 1024


def unzip_command(args):
    """Restore translations from an earlier run's artifact: only the expected JSON files, nothing else."""
    out = Path(args.target)
    total = 0
    with zipfile.ZipFile(args.zip) as archive:
        for info in archive.infolist():
            if info.is_dir():
                continue
            total += info.file_size
            if not SAFE_NAME.fullmatch(info.filename) or (out / info.filename).exists() or total > MAX_UNZIPPED or (info.external_attr >> 16) & 0o170000 == 0o120000:
                print(json.dumps({"diagnostics": [{"code": "KS_PIECES_ARCHIVE"}], "schemaVersion": 1}), file=sys.stderr)
                return 2
        for info in archive.infolist():
            if not info.is_dir():
                path = out / info.filename
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(archive.read(info))
    return 0


TAG_NAME = re.compile(r"v\d+\.\d+\.\d+")
WORKFLOW = ".github/workflows/docs.yml"


def trusted_run(run, repo, tag_commit, on_main):
    """True only for this repository's own docs workflow on a release tag, pushed or started on it, on a commit that is on main.
    A branch named like a tag, another workflow file or a fork's run never qualifies."""
    if not isinstance(run, dict):
        return False
    source = run.get("head_repository") or {}
    branch = run.get("head_branch") or ""
    sha = run.get("head_sha") or ""
    path = (run.get("path") or "").split("@")[0]
    return (run.get("event") in ("push", "workflow_dispatch") and source.get("full_name") == repo and path == WORKFLOW
            and TAG_NAME.fullmatch(branch) is not None and re.fullmatch(r"[0-9a-f]{40}", sha) is not None
            and tag_commit(branch) == sha and on_main(sha))


def git_tag_commit(tag):
    done = subprocess.run(["git", "rev-parse", "--verify", "-q", f"refs/tags/{tag}^{{commit}}"], capture_output=True, text=True)
    return done.stdout.strip() if done.returncode == 0 else None


def git_on_main(sha):
    return subprocess.run(["git", "merge-base", "--is-ancestor", sha, "origin/main"], capture_output=True).returncode == 0


def gh_api(path):
    return subprocess.run(["gh", "api", path], capture_output=True, check=True).stdout


def restore_command(args, api=gh_api, tag_commit=git_tag_commit, on_main=git_on_main):
    """Seed the translations from the newest artifact that a trusted release run uploaded. Nothing else is restored."""
    try:
        listing = json.loads(api(f"repos/{args.repo}/actions/artifacts?name=kscript-docs-locales&per_page=30"))["artifacts"]
    except (subprocess.CalledProcessError, OSError, ValueError, KeyError, TypeError):
        print("no earlier translations could be listed")
        return 0
    for artifact in listing:
        try:
            if artifact["expired"] or not isinstance(artifact["id"], int) or not isinstance(artifact["workflow_run"]["id"], int):
                continue
            run = json.loads(api(f"repos/{args.repo}/actions/runs/{artifact['workflow_run']['id']}"))
            if not trusted_run(run, args.repo, tag_commit, on_main):
                continue
            archive = Path(args.target).parent / "locales.zip"
            archive.write_bytes(api(f"repos/{args.repo}/actions/artifacts/{artifact['id']}/zip"))
        except (subprocess.CalledProcessError, OSError, ValueError, KeyError, TypeError):
            continue
        ns = argparse.Namespace(zip=str(archive), target=args.target)
        print(f"restored translations from the artifact of {run['head_branch']}")
        return unzip_command(ns)
    print("no trusted earlier translations")
    return 0


def languages_command(_args):
    import docs_translate
    print(",".join(sorted(docs_translate.LANGUAGES)))
    return 0


def summary_command(args):
    """A Markdown table of the keys still missing per language, and a few of the English texts."""
    report = json.loads(Path(args.report).read_text(encoding="utf-8"))
    sources = {}
    if args.pieces:
        for row in json.loads(Path(args.pieces).read_text(encoding="utf-8")):
            for lang in report:
                sources[key(lang, row["kind"], row["source"])] = row["source"]
    print("| Language | Missing keys (English fallback) |\n| --- | --- |")
    for lang, keys in sorted(report.items()):
        print(f"| {lang} | {len(keys)} |")
    for lang, keys in sorted(report.items()):
        if keys:
            print(f"::warning::{len(keys)} docs pieces have no {lang} translation and stay in English")
            for k in keys[:10]:
                text = re.sub(r"\s+", " ", sources.get(k, k))[:80].replace("\n", " ")
                print(f"  {lang} {k} {text}")
    return 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    one = sub.add_parser("pieces")
    one.add_argument("docs")
    one.add_argument("--output", required=True)
    one.add_argument("--site", default="", help="Also list the text of the site's own pages in this built site")
    two = sub.add_parser("apply")
    two.add_argument("docs")
    two.add_argument("--locales", required=True)
    two.add_argument("--langs", required=True)
    two.add_argument("--output", required=True)
    two.add_argument("--report", default="")
    two.add_argument("--min-coverage", type=float, default=0.5, help="A language is offered (tree kept, menu entry) only above this share of translated pieces")
    two.add_argument("--site", default="", help="The built site: also translate its own pages")
    two.add_argument("--site-output", default="", help="Where the translated site pages go (with --site)")
    two.add_argument("--english", action="store_true", help="Also write the English pages, with the menu, to the output root")
    three = sub.add_parser("unzip")
    three.add_argument("zip")
    three.add_argument("target")
    sub.add_parser("languages")
    five = sub.add_parser("restore")
    five.add_argument("--repo", required=True)
    five.add_argument("--target", required=True)
    four = sub.add_parser("summary")
    four.add_argument("report")
    four.add_argument("--pieces", default="")
    args = parser.parse_args(argv)
    handler = {"pieces": pieces_command, "apply": apply_command, "unzip": unzip_command, "languages": languages_command, "restore": restore_command, "summary": summary_command}
    return handler[args.command](args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
