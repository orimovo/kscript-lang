#!/usr/bin/env bash
# A rerun reuses GITHUB_SHA. Only a fresh dispatch can select the new main.
set -euo pipefail

current=$(gh api "repos/$GITHUB_REPOSITORY/git/ref/heads/main" --jq .object.sha)
if [[ $current != "$GITHUB_SHA" ]]; then
    message="main moved from $GITHUB_SHA to $current. Check the release and tag, then use Run workflow on main for a fresh cut. Re-running jobs keeps the old commit."
    echo "::error title=Release source changed::$message"
    echo "### Release source changed" >> "$GITHUB_STEP_SUMMARY"
    echo "$message" >> "$GITHUB_STEP_SUMMARY"
    exit 1
fi
