#!/usr/bin/env bash
# Puts what is committed here on GitHub, and with it the release that dev/release.ps1 made for the version in Cargo.toml.
#   bash dev/publish.sh "What is new"            the code only
#   bash dev/publish.sh "What is new" --release  and the release: from then on installed copies take it
# The public history is its own: one commit for each time this runs, on top of what is public. `gh` has to be signed in.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PATH:/c/Program Files/GitHub CLI"
says=$1
if [ "${2:-}" = --release ]; then
    powershell.exe -NoProfile -NonInteractive -File dev/verify-build.ps1 -ReleaseOutput
fi
repo=$(tr -d ' \r\n' < release/source.txt)
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "Commit first."; exit 1; }
read -r login id < <(gh api user --jq '"\(.login) \(.id)"' | tr -d '\r')
url="https://github.com/$repo.git"
push() { git -c credential.helper= -c 'credential.helper=!"C:/Program Files/GitHub CLI/gh.exe" auth git-credential' "$@"; }
at=${FROM:-HEAD}  # FROM=<commit>: something older than what is here now
before=$(push ls-remote "$url" refs/heads/main | cut -f1)
[ -z "$before" ] || push fetch -q "$url" main
export GIT_AUTHOR_NAME=$login GIT_COMMITTER_NAME=$login GIT_AUTHOR_EMAIL="$id+$login@users.noreply.github.com" GIT_COMMITTER_EMAIL="$id+$login@users.noreply.github.com"
# `notes` is for us alone.
export GIT_INDEX_FILE=$PWD/target/dev/public.index
git read-tree "$at"
git rm -rq --cached --ignore-unmatch notes
tree=$(git write-tree)
unset GIT_INDEX_FILE
! git ls-tree -r --name-only "$tree" | grep -q "^notes/" || { echo "The notes would go along."; exit 1; }
new=$(printf '%s\n\nCo-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>\n' "$says" | git commit-tree "$tree" ${before:+-p "$before"})
push push -q "$url" "$new:refs/heads/main"
echo "$repo: $new"
[ "${2:-}" = --release ] || exit 0
version=$(sed -n 's/^version = "\([0-9.]*\)".*/\1/p' Cargo.toml | head -1)
out=target/release-out
grep -q "\"version\":\"$version\"" $out/latest.json || { echo "target/release-out is not $version."; exit 1; }
sum=$(sha256sum $out/Meniscus-Setup.exe | cut -d' ' -f1)
grep -q "$sum" docs/INSTALLATION.md || echo "docs/INSTALLATION.md does not have the SHA-256 of this setup yet: $sum"
# What is new, then what everybody needs to know who downloads it.
notes=$(printf '%s\n\nFor Windows 11 on a 64-bit Intel or AMD processor. The setup has no Windows certificate, so Windows warns of an unknown publisher: [check that it is ours](https://github.com/%s/blob/main/docs/INSTALLATION.md#check-the-setup). An installed Meniscus updates by itself.\n\n`Meniscus-Setup.exe`, SHA-256\n`%s`\n' "$says" "$repo" "$sum")
gh release create "v$version" --repo "$repo" --target "$new" --title "Meniscus $version" --notes "$notes" $out/Meniscus-Setup.exe $out/latest.json $out/latest.json.sig
