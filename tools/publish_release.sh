#!/usr/bin/env bash
# Run on the trusted dispatch commit, never on the staged branch.
set -euo pipefail

repo="repos/$GITHUB_REPOSITORY"
target=${CANDIDATE:-$GITHUB_SHA}

require_base() {
    if [[ $(gh api "$repo/git/ref/heads/main" --jq .object.sha) != "$GITHUB_SHA" ]]; then
        echo "::error::main moved. Check the release state before starting another cut."
        exit 1
    fi
}

test "$GITHUB_REF" = refs/heads/main
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
if [[ -n ${CANDIDATE:-} ]]; then
    [[ $CANDIDATE =~ ^[0-9a-f]{40}$ ]]
    [[ $BRANCH =~ ^release-candidates/kscript-$GITHUB_RUN_ID-[0-9]+$ ]]
    test "$(git show -s --format=%P "$CANDIDATE")" = "$GITHUB_SHA"
    test "$(gh api "$repo/git/ref/heads/$BRANCH" --jq .object.sha)" = "$CANDIDATE"
    # Reproduce the entire tree from main so only the six version pins can differ.
    version=$(git show "$CANDIDATE:Cargo.toml" | python3 -c 'import sys,tomllib; print(tomllib.load(sys.stdin.buffer)["package"]["version"])')
    python3 -B tools/cut_release.py --version="$version" --write
    git add -- Cargo.toml image/Cargo.toml Cargo.lock install.sh install.ps1
    test "$(git write-tree)" = "$(git rev-parse "$CANDIDATE^{tree}")"
fi
version=$(python3 -B tools/cut_release.py --current)
tag="v$version"
cd dist
archives=(kscript-{linux,macos,windows}-{x64,arm64}-{dev,prod}.zip)
installers=(kscript-setup-{linux,macos}-{x64,arm64}-{dev,prod} kscript-setup-windows-{x64,arm64}-{dev,prod}.exe)
files=("${archives[@]}" "${installers[@]}")
test "$(find . -type f | wc -l)" -eq 24
for file in "${files[@]}"; do [[ -s $file && ! -L $file ]]; done
for file in "${archives[@]}"; do unzip -tq "$file"; done
sha256sum "${files[@]}" > SHA256SUMS
sha256sum --check SHA256SUMS

require_base
# Creating a ref fails atomically if that tag already exists. Never move a tag.
gh api "$repo/git/refs" -f ref="refs/tags/$tag" -f sha="$target"
gh release create "$tag" --verify-tag --prerelease --draft \
    --title "KScript $version preview" \
    --notes "Prebuilt KScript for Linux, macOS and Windows on x64 and ARM64. See the [installation guide](https://github.com/$GITHUB_REPOSITORY/blob/$tag/docs/install.md) for profiles, requirements and limitations." \
    SHA256SUMS "${files[@]}"
draft=$(gh release view "$tag" --json databaseId,isDraft --jq 'select(.isDraft) | .databaseId')
[[ $draft =~ ^[0-9]+$ ]]
verify=$(mktemp -d "$RUNNER_TEMP/release.XXXXXXXX")
sha256sum SHA256SUMS "${files[@]}" | sed 's/^/sha256:/' | LC_ALL=C sort > "$verify/expected"
gh api "$repo/releases/$draft/assets?per_page=100" --jq '.[] | "\(.digest)  \(.name)"' \
    | LC_ALL=C sort > "$verify/uploaded"
diff -u "$verify/expected" "$verify/uploaded"
require_base
test "$(gh api "$repo/git/ref/tags/$tag" --jq .object.sha)" = "$target"
gh release edit "$tag" --draft=false --prerelease

# Both online installers follow the version on main. Only promote usable downloads.
gh release download "$tag" --dir "$verify"
cmp SHA256SUMS "$verify/SHA256SUMS"
(cd "$verify" && sha256sum --check --strict SHA256SUMS)
test "$(gh api "$repo/git/ref/tags/$tag" --jq .object.sha)" = "$target"
if [[ -n ${CANDIDATE:-} ]]; then
    require_base
    gh api --method PATCH "$repo/git/refs/heads/main" -f sha="$target" -F force=false
    git -c credential.helper= -c 'credential.helper=!gh auth git-credential' \
        push --force-with-lease="refs/heads/$BRANCH:$target" origin ":refs/heads/$BRANCH" \
        || echo "::warning::Could not clean up $BRANCH. Check the branch before deleting it."
fi
echo "Published [KScript $tag](https://github.com/$GITHUB_REPOSITORY/releases/tag/$tag) at $target. Verified all 24 downloads." >> "$GITHUB_STEP_SUMMARY"
