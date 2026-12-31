#!/usr/bin/env bash
# Run on the trusted dispatch commit, never on the staged branch.
set -euo pipefail

repo="repos/$GITHUB_REPOSITORY"
target=${CANDIDATE:-$GITHUB_SHA}
guard=$(dirname "$(realpath "$0")")/require_release_base.sh

test "$GITHUB_REF" = refs/heads/main
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
if [[ -n ${CANDIDATE:-} ]]; then
    [[ $CANDIDATE =~ ^[0-9a-f]{40}$ ]]
    [[ $BRANCH =~ ^release/kscript-$GITHUB_RUN_ID-[0-9]+$ ]]
    test "$(git show -s --format=%P "$CANDIDATE")" = "$GITHUB_SHA"
    test "$(gh api "$repo/git/ref/heads/$BRANCH" --jq .object.sha)" = "$CANDIDATE"
    # Reproduce the entire tree from main so only the version pins, the catalogue
    # pin, the site lock and the deployment's kscript/server can differ. The
    # catalogue never goes back.
    git show "$GITHUB_SHA:catalogue.json" > "${RUNNER_TEMP}/main-catalogue.json"
    git show "$CANDIDATE:catalogue.json" > catalogue.json
    python3 -B tools/catalogue.py check --not-older-than "${RUNNER_TEMP}/main-catalogue.json"
    git show "$CANDIDATE:site/kscript.lock" > site/kscript.lock
    if ! git diff --quiet "$GITHUB_SHA" "$CANDIDATE" -- site/deploy; then
        old=$(mktemp -d "$RUNNER_TEMP/deploy.XXXXXXXX")
        for name in kscript.json kscript.command-deploy.lock; do
            cp "site/deploy/$name" "$old/$name"
            git show "$CANDIDATE:site/deploy/$name" > "site/deploy/$name"
        done
        python3 -B tools/cut_release.py --renews "$old"
        git add -- site/deploy/kscript.json site/deploy/kscript.command-deploy.lock
    fi
    version=$(git show "$CANDIDATE:Cargo.toml" | python3 -c 'import sys,tomllib; print(tomllib.load(sys.stdin.buffer)["package"]["version"])')
    python3 -B tools/cut_release.py --version="$version" --write
    git add -- Cargo.toml image/Cargo.toml Cargo.lock install.sh install.ps1 catalogue.json site/kscript.lock
    test "$(git write-tree)" = "$(git rev-parse "$CANDIDATE^{tree}")"
fi
version=$(python3 -B tools/cut_release.py --current)
tag="v$version"
cd dist
archives=(kscript-{linux,macos,windows}-{x64,arm64}-{dev,prod}.zip)
installers=(kscript-setup-{linux,macos}-{x64,arm64}-{dev,prod} kscript-setup-windows-{x64,arm64}-{dev,prod}.exe)
# What `kscript build --app` puts a program into for another system.
runtimes=(kscript-runtime-{linux,macos,windows}-{x64,arm64})
files=("${archives[@]}" "${installers[@]}" "${runtimes[@]}")
test "$(find . -type f | wc -l)" -eq 30
# Editors read the extension on its own. It is the one inside every developer archive.
vsix=kscript-ide.vsix
unzip -p kscript-linux-x64-dev.zip "$vsix" > "$vsix"
for file in kscript-*-dev.zip; do unzip -p "$file" "$vsix" | cmp - "$vsix"; done
files+=("$vsix")
for file in "${files[@]}"; do [[ -s $file && ! -L $file ]]; done
for file in "${archives[@]}"; do unzip -tq "$file"; done
# Installed KScripts refuse a larger setup, so no update could take this release.
for file in "${installers[@]}"; do
    [[ $(stat -c %s "$file") -le 33554432 ]] || { echo "$file is above 32 MiB" >&2; exit 1; }
done
sha256sum "${files[@]}" > SHA256SUMS
sha256sum --check SHA256SUMS

bash "$guard"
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
bash "$guard"
test "$(gh api "$repo/git/ref/tags/$tag" --jq .object.sha)" = "$target"
gh release edit "$tag" --draft=false --prerelease

# Both online installers follow the version on main. Only promote usable downloads.
gh release download "$tag" --dir "$verify"
cmp SHA256SUMS "$verify/SHA256SUMS"
(cd "$verify" && sha256sum --check --strict SHA256SUMS)
test "$(gh api "$repo/git/ref/tags/$tag" --jq .object.sha)" = "$target"
echo "Published [KScript $tag](https://github.com/$GITHUB_REPOSITORY/releases/tag/$tag) at $target. Verified all ${#files[@]} downloads." >> "$GITHUB_STEP_SUMMARY"

# main takes changes only through a pull request, so never write to it from here.
if [[ -n ${CANDIDATE:-} ]]; then
    body="Moves the version and installer pins to $tag, which is already published and verified.

Head must be \`$target\`, the commit that passed this run's checks. Merge with a merge commit so the tag stays in history, then delete \`$BRANCH\`:

    gh pr merge $BRANCH --merge --delete-branch --match-head-commit $target"
    if [[ $(gh api "$repo/git/ref/heads/$BRANCH" --jq .object.sha) != "$target" ]] ||
        ! pr=$(gh pr create --repo "$GITHUB_REPOSITORY" --base main --head "$BRANCH" \
            --title "Release $tag" --body "$body"); then
        echo "::error title=Release pull request not opened::$tag is published but main is unchanged. Push a release/ branch at commit $target, open a pull request into main and merge it with a merge commit."
        exit 1
    fi
    echo "Merge $pr with a merge commit to move the installers to $tag." >> "$GITHUB_STEP_SUMMARY"
fi
