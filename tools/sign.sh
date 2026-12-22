#!/bin/sh
# Signs version.txt in folder $1 with the private key file $2.
set -eu
out=$1
key=$2
public=${KGB_PUBLIC_KEY:-$(dirname "$0")/release.pub}
package="$out/kgb.cia"
rm -f "$out/version.txt.sig"
case "$(realpath "$key")" in
    "$(realpath "$(dirname "$0")/..")"/*)
        echo "$key is inside the repository; keep the key outside it" >&2
        exit 1 ;;
esac
sum=$({ sha256sum "$package" 2>/dev/null || shasum -a 256 "$package"; } | cut -d ' ' -f 1)
if [ "$(cut -f 2 "$out/version.txt")" != "$sum" ]; then
    echo "$out/version.txt does not name $package" >&2
    exit 1
fi
trap 'rm -f "$out/version.txt.sig.part"' EXIT
openssl pkeyutl -sign -inkey "$key" -rawin -in "$out/version.txt" -out "$out/version.txt.sig.part"
openssl pkeyutl -verify -pubin -inkey "$public" -rawin -in "$out/version.txt" \
    -sigfile "$out/version.txt.sig.part" > /dev/null
mv "$out/version.txt.sig.part" "$out/version.txt.sig"
