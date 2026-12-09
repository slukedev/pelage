#!/usr/bin/env bash
# usage: sources.sh: fail unless every git dependency is pinned to a commit, and every zed crate,
#   in each Cargo.toml and in Cargo.lock, is at the one revision the root Cargo.toml names.
#   cargo deny checks which repositories are allowed; this checks the revisions within them.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

zed=https://github.com/zed-industries/zed
rev=$(grep -oE "git = \"$zed\", rev = \"[0-9a-f]{40}\"" Cargo.toml | head -n 1 | grep -oE '[0-9a-f]{40}')
[[ -n $rev ]] || { echo "sources: no 40-hex zed rev in Cargo.toml" >&2; exit 1; }

fail=0

# A zed dependency in any manifest names the same full revision.
while IFS= read -r line; do
  printf 'FAIL  %s\n' "$line"
  fail=1
done < <(grep -nE "git = \"$zed\"" Cargo.toml crates/*/Cargo.toml | grep -v "rev = \"$rev\"")

# A locked git source is `git+<url>?rev=<sha>#<sha>`: a branch, a tag or a short rev fails.
while IFS= read -r source; do
  if [[ ! $source =~ ^git\+([^?#]+)\?rev=([0-9a-f]{40})#([0-9a-f]{40})$ ]] \
    || [[ ${BASH_REMATCH[2]} != "${BASH_REMATCH[3]}" ]]; then
    printf 'FAIL  %s is not pinned to a full commit\n' "$source"
    fail=1
  elif [[ ${BASH_REMATCH[1]} == "$zed" && ${BASH_REMATCH[2]} != "$rev" ]]; then
    printf 'FAIL  %s is not at %s\n' "$source" "$rev"
    fail=1
  fi
done < <(sed -n 's/^source = "\(git+[^"]*\)"$/\1/p' Cargo.lock | sort -u)

(( fail )) || printf 'ok    every git source is pinned; zed is at %s\n' "$rev"
exit "$fail"
