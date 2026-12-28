#!/usr/bin/env bash
# Deletes the Actions caches of $REPO that tools/cache_cleanup.kscript names.
set -euo pipefail

# A key is text that the workflow of a pull request chooses. It must not end a
# field or a line.
list=$(gh api --paginate "repos/$REPO/actions/caches?per_page=100" --jq \
  '.actions_caches[] | [.id, .ref, .key, .version, .created_at, .last_accessed_at] | map(tostring | gsub("[[:cntrl:]]"; " ")) | join("\t")')
caches=()
if [[ -n "$list" ]]; then
  while IFS= read -r entry; do caches+=("$entry"); done <<< "$list"
fi
words=()
for cache in "${caches[@]}"; do words+=(--caches "$cache"); done

# The program gets no token.
stale=$(env -u GH_TOKEN -u GITHUB_TOKEN bash tools/kscript_tool.sh cache_cleanup "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "${words[@]}")
count=0 failed=0
while IFS= read -r id; do
  [[ "$id" =~ ^[0-9]+$ ]] || continue
  count=$((count + 1))
  # Already evicted, or removed by another run.
  gh api -X DELETE "repos/$REPO/actions/caches/$id" > /dev/null 2>&1 < /dev/null || failed=$((failed + 1))
done <<< "$stale"
echo "listed=${#caches[@]} stale=$count failed=$failed"
