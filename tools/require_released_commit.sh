#!/usr/bin/env bash
# Accept a release tag's commit: one on main, or exactly the version bump of one. The release
# workflow tags its commit before the pull request that brings it to main is merged.
# usage: require_released_commit.sh vX.Y.Z
set -euo pipefail

tag=$1
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
sha=$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}")
test "$(git rev-parse HEAD)" = "$sha"
version=$(git show "$sha:Cargo.toml" | python3 -c 'import sys, tomllib; print(tomllib.load(sys.stdin.buffer)["package"]["version"])')
test "$version" = "${tag#v}"
if git merge-base --is-ancestor "$sha" origin/main; then exit 0; fi

parent=$(git show -s --format=%P "$sha")
[[ $parent =~ ^[0-9a-f]{40}$ ]] || exit 1
git merge-base --is-ancestor "$parent" origin/main
# main's own copy makes the change again, so nothing else can differ.
temp=$(mktemp -d)
trap 'git worktree remove --force "$temp/tree"; rmdir "$temp"' EXIT
git worktree add --quiet --detach "$temp/tree" "$parent"
cd "$temp/tree"
# The catalogue pin and the site lock are the release's own. The pin never goes back.
git show "$parent:catalogue.json" > "$temp/catalogue.json"
git show "$sha:catalogue.json" > catalogue.json
python3 -B tools/catalogue.py check --not-older-than "$temp/catalogue.json"
rm "$temp/catalogue.json"
git show "$sha:site/kscript.lock" > site/kscript.lock
python3 -B tools/cut_release.py --version="${tag#v}" --write > /dev/null
git add -- Cargo.toml image/Cargo.toml Cargo.lock install.sh install.ps1 catalogue.json site/kscript.lock
test "$(git write-tree)" = "$(git rev-parse "$sha^{tree}")"
