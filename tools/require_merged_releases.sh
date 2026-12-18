#!/usr/bin/env bash
# A release pull request that was never merged leaves main on old version pins,
# and hides its tag from the catalogue no-downgrade check.
set -euo pipefail

unmerged=$(git tag --list 'v*' --no-merged HEAD | tr '\n' ' ')
if [[ -n $unmerged ]]; then
    echo "::error title=Release not on main::Merge these release tags into main with a merge commit first: $unmerged"
    exit 1
fi
