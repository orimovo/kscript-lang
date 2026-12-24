#!/usr/bin/env python3
"""Reuse the original site's translations for the site's pages where the English is unchanged.

  python3 -B tools/site_locale_import.py --old-locales PATH/site/locales --site target/site --output site/locales

The original site kept its words in locales/<code>.json, one file a language, with the same keys in each.
Where one of its English values is exactly a piece of text on a page of the built site, its translation
in each language is stored as that piece's translation (locales/<lang>/site-import.json), after the same
checks every stored translation passes before it is inserted. A piece that wraps such a value in a link or
a tab gets it too. Nothing is sent anywhere. Pieces with no
match stay for the release step to translate.
"""
import argparse
from html import unescape
import json
from pathlib import Path
import re
import sys

import docs_pieces
import docs_translate

# Tags that nothing closes.
VOID = re.compile(r"<(?:br|hr|img|input)\b|<.*/>$")


def flatten(data, prefix=""):
    for name, value in data.items():
        if isinstance(value, dict):
            yield from flatten(value, prefix + name + ".")
        elif isinstance(value, str):
            yield prefix + name, value


def wrapped(source, translate):
    """The piece with its words replaced one by one, or None when a word has no translation.

    A link such as "Web pages →" or a tab with a file name holds more than the words the original
    site kept. Text in code and hidden from readers stays, and so do file names.
    """
    parts, keep, changed = re.split(r"(<[^>]*>)", source), 0, False
    for at, part in enumerate(parts):
        if part.startswith("<"):
            if part.startswith("</"):
                keep = max(0, keep - 1)
            elif not VOID.match(part) and (keep or part.startswith("<code") or 'aria-hidden="true"' in part):
                keep += 1
        elif not keep and part.strip() and not re.fullmatch(r"[\w./-]+\.\w+", part.strip()):
            value = translate(part.strip())
            if not value:
                return None
            parts[at], changed = part.replace(part.strip(), value), True
    return "".join(parts) if changed else None


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--old-locales", required=True)
    parser.add_argument("--site", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args(argv)
    folder = Path(args.old_locales)
    english = dict(flatten(json.loads((folder / "en.json").read_text(encoding="utf-8"))))
    by_text = {}
    for name, value in english.items():
        if "{" not in value:
            by_text.setdefault(value, name)
            by_text.setdefault(unescape(value), name)
    pieces = docs_pieces.collect(Path(args.site), site=True)
    counts = {}
    for lang in docs_pieces.LANGUAGE_NAMES:
        path = folder / f"{lang}.json"
        if lang == "en" or not path.is_file():
            continue
        translated = dict(flatten(json.loads(path.read_text(encoding="utf-8"))))
        found = {}
        def translate(text):
            name = by_text.get(text) or by_text.get(unescape(text))
            value = translated.get(name) if name else None
            return value if value and "{" not in value else None

        for kind, source in pieces:
            value = translate(source) or (wrapped(source, translate) if kind == "html" else None)
            if value and docs_pieces.safe(kind, source, value):
                found[docs_pieces.key(lang, kind, source)] = value
        if found:
            docs_translate.write_locale(args.output, lang, "site-import", found)
        counts[lang] = len(found)
    print(json.dumps({"pieces": len(pieces), "imported": counts}))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
