# Development status

[Roadmap](roadmap.md) · [Design](../README.md)

## Milestone 0 in progress

Run `python3 -B tools/check.py` from the repository root with Python 3.10 or newer. It checks local Markdown file links, fenced JSON, chapter indexing, fixture inventory and negative tests offline. Run `actionlint` for workflow validation.

The compatibility baseline uses [original KScript 6e7ff412](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38) and .NET SDK 11.0.100. Build that revision separately with `dotnet build KScriptApp -c Release`. From this repository run the following with the path to that build.

```sh
python3 -B tools/check.py --reference ../reference/KScriptApp/bin/Release/net11.0/KScript
```

| Legacy fixture | Expected result | Migration target |
| --- | --- | --- |
| email | Domain normalised to example.com | Preserve |
| flags | One named alternative and negated flag produce silent | Preserve binding, remove sigils |
| conflict | Exit 3 and argument diagnostic at line 4 column 27 | Preserve rejection, remap spans |

The CI workflow runs both lanes and aggregates their results. Branch protection, full feature inventory, cross-platform execution, reproducible performance baselines and release automation remain outstanding.
