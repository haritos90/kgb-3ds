#!/bin/sh
# Prints what built release $1: the commit and each tool.
set -u
first() { "$@" 2>&1 | sed -n '/./{p;q;}'; }
digest() { { sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -d ' ' -f 1; }
changed=$(git diff --quiet HEAD 2>/dev/null || echo ' with changes')
printf 'KGB\t%s\n' "$1"
printf 'commit\t%s%s\n' "$(git rev-parse HEAD 2>/dev/null)" "$changed"
printf 'rustc\t%s\n' "$(first rustc --version)"
printf 'cargo-3ds\t%s\n' "$(first cargo 3ds --version)"
printf 'devkitARM\t%s\n' "$(first "$DEVKITARM/bin/arm-none-eabi-gcc" --version)"
printf 'libctru\tsha256 %s\n' "$(digest "$DEVKITPRO/libctru/lib/libctru.a")"
printf 'makerom\t%s\n' "$(first makerom)"
printf 'bannertool\t%s\n' "$(first bannertool)"
