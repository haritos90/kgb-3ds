#!/bin/sh
# Prints what built release $1: the commit, who and each tool.
set -u
first() { "$@" 2>&1 | sed -n '/./{p;q;}'; }
digest() { { sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -d ' ' -f 1; }
changed=$([ -z "$(git status --porcelain 2>&1)" ] || echo ' with changes')
head=$(git rev-parse HEAD 2>/dev/null)
tagged=$(git rev-parse --verify --quiet "refs/tags/v$1^{commit}")
printf 'KGB\t%s\n' "$1"
printf 'commit\t%s%s\n' "$head" "$changed"
printf 'tag\t%s\n' "$([ -n "$tagged" ] && [ "$tagged" = "$head" ] && echo "v$1" || echo none)"
printf 'tree\t%s\n' "$(git rev-parse "HEAD^{tree}" 2>/dev/null)"
printf 'built by\t%s\n' "$([ -n "${CI:-}" ] && echo ci || echo local)"
printf 'rustc\t%s\n' "$(first rustc --version)"
printf 'cargo-3ds\t%s\n' "$(first cargo 3ds --version)"
printf 'devkitARM\t%s\n' "$(first "$DEVKITARM/bin/arm-none-eabi-gcc" --version)"
printf 'libctru\tsha256 %s\n' "$(digest "$DEVKITPRO/libctru/lib/libctru.a")"
printf 'makerom\t%s\n' "$(first makerom)"
printf 'bannertool\t%s\n' "$(first bannertool)"
