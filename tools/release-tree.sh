#!/bin/sh
# Refuses to build release $1 from anything but its clean tag.
set -eu
tag="v$1"
# Ignored on purpose: what builds and folder views leave.
leftover='^!! ((out|target)/?|(.*/)?(__pycache__/|\.DS_Store))$'
refuse() {
    echo "no release from here: $1" >&2
    exit 1
}
[ -z "${RUSTFLAGS:-}${CARGO_ENCODED_RUSTFLAGS:-}" ] || refuse "RUSTFLAGS is set, which changes the program"
head=$(git rev-parse --verify --quiet HEAD) || refuse "no commit"
tagged=$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}") || refuse "there is no tag $tag"
[ "$tagged" = "$head" ] || refuse "the tag $tag is on another commit"
# Ignored files too: another list may hide a file.
status=$(git status --porcelain --ignored=matching --untracked-files=all)
loose=$(printf '%s\n' "$status" | grep -vE "$leftover" | grep . || true)
[ -z "$loose" ] || refuse "files differ from the tag $tag:
$loose"
