# `docs_translate.py --now`

`tools/docs_translate.py --now` sends the translation requests to the Responses API in parallel, eight at a
time (`--workers`, up to 64), instead of as one Batch job. It takes minutes and costs twice as much. `--max-usd` counts the doubled
price. Busy or lost requests are retried; a refused key stops the run. Results are saved every 100 requests.
The `docs.yml` job is unchanged and still uses the Batch job.

Check: `python3 -B tools/test_docs_translate.py`. The real API has not been called.

The first run refused about 13,400 pieces twice. About 95% were signatures and `KS_` codes, which the echo
check rejects because they must not change. They are now kept as they are without a request. The old
`site/locales/denylist.json` is removed so that the rest are tried once more.
