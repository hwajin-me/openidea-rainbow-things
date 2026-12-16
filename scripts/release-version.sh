#!/bin/sh
# A packaging revision gets its own tag and assets, but keeps the plugin version.
set -eu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' plugin.toml | head -1)
test -n "$version"
case "$1" in
    "v$version") ;;
    "v$version-repack."*)
        revision=${1#"v$version-repack."}
        case "$revision" in ''|0*|*[!0-9]*) echo "Invalid packaging revision: $1" >&2; exit 1 ;; esac
        ;;
    *) echo "Tag $1 does not match plugin version $version" >&2; exit 1 ;;
esac
echo "$version"
