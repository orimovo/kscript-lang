#!/usr/bin/env python3
"""Reuse the original site's translations for the site's pages where the English is unchanged.

  python3 -B tools/site_locale_import.py --old-locales PATH/site/locales --site target/site --output site/locales

The original site kept its words in locales/<code>.json, one file a language, with the same keys in each.
Where one of its English values is exactly a piece of text on a page of the built site, its translation
in each language is stored as that piece's translation (locales/<lang>/site-import.json), after the same
checks every stored translation passes before it is inserted. Nothing is sent anywhere. Pieces with no
match stay for the release step to translate.
"""
import argparse
from html import unescape
import json
from pathlib import Path
import sys

import docs_pieces
import docs_translate


def flatten(data, prefix=""):
    for name, value in data.items():
        if isinstance(value, dict):
            yield from flatten(value, prefix + name + ".")
        elif isinstance(value, str):
            yield prefix + name, value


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
        for kind, source in pieces:
            name = by_text.get(source) or by_text.get(unescape(source))
            value = translated.get(name) if name else None
            if value and "{" not in value and docs_pieces.safe(kind, source, value):
                found[docs_pieces.key(lang, kind, source)] = value
        if found:
            docs_translate.write_locale(args.output, lang, "site-import", found)
        counts[lang] = len(found)
    print(json.dumps({"pieces": len(pieces), "imported": counts}))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
