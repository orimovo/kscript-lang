# A pull request waits for a yes

Mergify queued every green pull request by itself. On 25 December that landed #374 before its join was read, and #381 before the change that it should follow.

`.mergify.yml` now asks for the label `ready-to-land`. `@mergifyio queue` still works, and `do-not-merge` still holds one back.

Not tested before the merge: Mergify reads this file from main. The documentation says that the value of the repository wins over the shared one.
