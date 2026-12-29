# Scurry runs from one reviewed commit

Every workflow names Scurry by the full commit of v0.3.0-beta.11 instead of the `latest` tag, by decision of the user. The cleanup job runs the cleanup action itself, because the reusable workflow loads it by tag. This merges after 0.21.0 is published.

Check: `python3 -B tools/check.py`. It requires one full commit everywhere and no reusable Scurry workflow. Not run: full CI and the cleanup job.
