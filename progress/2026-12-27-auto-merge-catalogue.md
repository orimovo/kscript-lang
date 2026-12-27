# The catalogue raise queues itself

The compatibility job's pull request that raises `catalogue.json` now enters the merge queue without a label, by the owner's decision of 27 December. Such pull requests waited for a label and were often overtaken. Every other pull request still needs one. [Rule](../docs/ci-cd.md#what-the-merge-queue-tests).

Checked: `python3 -B tools/check.py`. Mergify reads the rules on `main`, so the exception is untested until the next catalogue raise.
