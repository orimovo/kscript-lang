#!/usr/bin/env bash
# A sibling producer publishes exactly one immutable artifact for this run attempt.
set -euo pipefail
started=$SECONDS
while (( SECONDS - started < 600 )); do
  id=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/artifacts?name=bundle-$GITHUB_RUN_ATTEMPT" \
    --jq '.artifacts[] | select(.expired == false) | .id') || exit 1
  if [[ $id =~ ^[0-9]+$ ]]; then
    echo "Bundle ready after $((SECONDS - started))s"
    exit 0
  fi
  sleep 5
done
echo 'No bundle from this attempt after 10 minutes' >&2
exit 1
