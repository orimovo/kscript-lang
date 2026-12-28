# Raises start by themselves and pin what they tested

- `catalogue-watch.yml` checks for a newer `catalog/*` release every 15 minutes and starts Catalogue compatibility. No new secret or token.
- A manual or watch-started run no longer includes `optimised-native`. The Sunday schedule still does, with its own issue.
- The results workflow pins the tag the run tested. It used to pin the newest at the time it ran, so lang #644 named `catalog/1231.1` after a run that tested 1230.1.

Checks: `python3 -B tools/check.py`. Not run: the workflows themselves. The first new release shows whether a watch-started run triggers the results workflow.
