# Docs translations for nine languages

- Added `site/locales/<lang>/machine.json`, translated by Claude agents instead of the OpenAI batch, which hit its item cap in the v0.14.0 release run.
- Each piece passed the same checks as `tools/docs_translate.py` (`acceptable` and `safe`). 71,804 pieces accepted.
- Left in English: code, names and file names, and a few pieces holding backticks or `<...>` that the checks refuse.
- They apply from the next release. Later new pieces still use the workflow's translator.
