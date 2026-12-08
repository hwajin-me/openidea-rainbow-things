#!/usr/bin/env bash
# Open (or update) the registry PR for a released version and wait for its CI.
# Usage: scripts/registry-pr.sh [X.Y.Z]   (default: version in plugin.toml)
# Needs: gh (logged in, fork hwajin-me/openidea-plugins), git, curl, shasum.
set -euo pipefail

ID=hwajin.rainbow-things
SRC=hwajin-me/openidea-rainbow-things
UPSTREAM=l0ng-ai/openidea-plugins
FORK=hwajin-me/openidea-plugins

v="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../plugin.toml" | head -1)}"
file="$ID-$v.oiplugin"
url="https://github.com/$SRC/releases/download/v$v/$file"

# One run per version at a time (stale locks: remove the directory).
lock="${TMPDIR:-/tmp}/registry-pr-$v.lock"
mkdir "$lock" 2>/dev/null || { echo "already running for $v ($lock)"; exit 1; }
work=$(mktemp -d); trap 'rm -rf "$work" "$lock"' EXIT

# Skip when any open PR of ours already adds this version (whatever its branch).
for n in $(gh pr list -R "$UPSTREAM" --author "${FORK%%/*}" --state open --json number -q '.[].number'); do
  if gh pr diff "$n" -R "$UPSTREAM" | grep -q "^+version = \"$v\""; then
    echo "PR #$n already adds $v: https://github.com/$UPSTREAM/pull/$n"
    gh pr checks "$n" -R "$UPSTREAM" --watch --fail-fast; exit $?
  fi
done
curl -fsSL "$url" -o "$work/$file"          # fails if the release has no package yet
sha=$(shasum -a 256 "$work/$file" | cut -d' ' -f1)

git clone -q --depth 1 "https://github.com/$UPSTREAM" "$work/repo"
cd "$work/repo"
entry="plugins/$ID.toml"
if grep -q "^version = \"$v\"" "$entry"; then echo "$v is already listed upstream"; exit 0; fi
printf '\n[[versions]]\nversion = "%s"\npackage = "%s"\nsha256 = "%s"\n' "$v" "$url" "$sha" >> "$entry"

branch="rainbow-things-$v"
git checkout -q -b "$branch"
git add "$entry"
git commit -q -m "Update $ID to $v"
git push -q -f "https://github.com/$FORK" "$branch"

pr=$(gh pr list -R "$UPSTREAM" --head "$branch" --json number -q '.[0].number')
if [ -z "$pr" ]; then
  pr=$(gh pr create -R "$UPSTREAM" --head "${FORK%%/*}:$branch" \
        --title "Update $ID to $v" --body "Adds $v ($url, sha256 $sha)." | sed 's|.*/||')
fi
echo "PR #$pr: https://github.com/$UPSTREAM/pull/$pr"

# Registry CI downloads the package, checks sha256 + signature, builds the index.
gh pr checks "$pr" -R "$UPSTREAM" --watch --fail-fast
echo "CI passed. Published once the maintainers merge the PR and the index run on main succeeds."
