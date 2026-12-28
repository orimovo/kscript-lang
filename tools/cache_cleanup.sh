#!/usr/bin/env bash
# Deletes the Actions caches of $REPO that tools/cache_cleanup.kscript names.
set -euo pipefail

list=$(gh api --paginate "repos/$REPO/actions/caches?per_page=100" --jq \
  '.actions_caches[] | [.id, .ref, .key, .version, .created_at, .last_accessed_at] | map(tostring) | join("\t")')
caches=()
if [[ -n "$list" ]]; then mapfile -t caches <<< "$list"; fi
words=()
for cache in "${caches[@]}"; do words+=(--caches "$cache"); done

stale=$(bash tools/kscript_tool.sh cache_cleanup "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "${words[@]}")
count=0 failed=0
for id in $stale; do
  count=$((count + 1))
  # Already evicted, or removed by another run.
  gh api -X DELETE "repos/$REPO/actions/caches/$id" > /dev/null 2>&1 || failed=$((failed + 1))
done
echo "listed=${#caches[@]} stale=$count failed=$failed"
