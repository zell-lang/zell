#!/bin/sh
# Installs a Zell toolchain on Linux or macOS (docs/PLATFORMS.md, "Установка"):
#
#   curl -fsSL https://raw.githubusercontent.com/zell-lang/zell/master/scripts/install.sh | sh
#   sh install.sh [--version X.Y.Z] [--dir ~/.zell] [--bin ~/.local/bin] [--from zell-X-host.tar.gz]
#
# Downloads zell-<version>-<host>.tar.xz (or .tar.gz) from $ZELL_DIST_URL (a
# directory of release files; default: the GitHub release of that version, or
# of the latest one, whose VERSION file names it), checks its .sha256 and
# unpacks it straight into <dir> ($ZELL_HOME, else ~/.zell), one root like
# Go's GOROOT: <dir>/bin, std, targets, tools, VERSION. An update replaces
# bin, std, targets and tools in place; the package store and the rest of
# <dir> are kept. bin/zell, bin/zell-lsp and bin/zell-mcp are linked into
# ~/.local/bin (or $ZELL_BIN_DIR, --bin; `--bin ""` links nothing). The
# toolchain is self-contained (bin/lld and the link inputs of every target in
# targets/): nothing else needs to be installed; `zell doctor` checks it.
set -eu
version=${ZELL_VERSION:-latest}
dir=${ZELL_HOME:-$HOME/.zell}
bindir=${ZELL_BIN_DIR:-$HOME/.local/bin}
from=""
while [ $# -gt 0 ]; do
    case "$1" in
        --version) shift; version=$1 ;;
        --dir) shift; dir=$1 ;;
        --bin) shift; bindir=$1 ;;
        --from) shift; from=$1 ;;
        *) echo "install.sh: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) host=linux-amd64 ;;
    Linux-aarch64 | Linux-arm64) host=linux-arm64 ;;
    Darwin-arm64) host=macos-arm64 ;;
    Darwin-x86_64) host=macos-amd64 ;;
    *) echo "install.sh: no prebuilt toolchain for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fetch() { # url file
    if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"; else wget -q "$1" -O "$2"; fi
}
if [ -n "$from" ]; then
    archive=$from
else
    if [ -n "${ZELL_DIST_URL:-}" ]; then
        url=$ZELL_DIST_URL             # a directory of release files (VERSION, archives)
    elif [ "$version" = latest ]; then
        url=https://github.com/zell-lang/zell/releases/latest/download
    else
        url=https://github.com/zell-lang/zell/releases/download/v$version
    fi
    if [ "$version" = latest ]; then
        fetch "$url/VERSION" "$tmp/VERSION" || { echo "install.sh: cannot read $url/VERSION; pass --version" >&2; exit 1; }
        version=$(cat "$tmp/VERSION")
    fi
    # .tar.xz (smaller) when this system's tar can unpack it, else .tar.gz
    ext=tar.gz
    if command -v xz >/dev/null 2>&1; then ext=tar.xz; fi
    archive="$tmp/zell-$version-$host.$ext"
    echo "downloading $url/zell-$version-$host.$ext"
    if ! fetch "$url/zell-$version-$host.$ext" "$archive" 2>/dev/null; then
        [ "$ext" = tar.xz ] || { echo "install.sh: cannot download $url/zell-$version-$host.$ext" >&2; exit 1; }
        ext=tar.gz
        archive="$tmp/zell-$version-$host.$ext"
        echo "downloading $url/zell-$version-$host.$ext"
        fetch "$url/zell-$version-$host.$ext" "$archive"
    fi
    if fetch "$url/zell-$version-$host.$ext.sha256" "$tmp/sum" 2>/dev/null; then
        want=$(cut -d' ' -f1 < "$tmp/sum")
        got=$( (sha256sum "$archive" 2>/dev/null || shasum -a 256 "$archive") | cut -d' ' -f1)
        [ "$want" = "$got" ] || { echo "install.sh: checksum mismatch ($got, expected $want)" >&2; exit 1; }
    fi
fi
mkdir -p "$dir"
case "$archive" in
    *.xz) unpack="xz -dc" ;;
    *) unpack="gzip -dc" ;;
esac
# An earlier install here (VERSION marks it): drop what the archive brings,
# so files removed upstream do not linger. Only then, so a --dir that is not
# a zell root never loses its own bin/ or tools/.
previous=""
[ -f "$dir/VERSION" ] && previous=$(cat "$dir/VERSION")
if [ -n "$previous" ]; then
    rm -rf "$dir/bin" "$dir/std" "$dir/targets" "$dir/tools"
fi
$unpack < "$archive" | tar xf - -C "$dir" --strip-components 1
version=$(cat "$dir/VERSION")
# The versioned layout of earlier installers (<dir>/toolchain/zell-<ver>-<host>).
if ls -d "$dir"/toolchain/zell-* >/dev/null 2>&1; then
    rm -rf "$dir/toolchain"
    echo "removed the old versioned toolchains in $dir/toolchain"
fi
if [ -n "$previous" ] && [ "$previous" != "$version" ]; then what="updated $previous -> $version"; else what="installed $version"; fi
if [ -n "$bindir" ]; then
    mkdir -p "$bindir"
    for t in zell zell-lsp zell-mcp; do
        [ -e "$dir/bin/$t" ] && ln -sf "$dir/bin/$t" "$bindir/$t"
    done
    echo "$what in $dir; zell, zell-lsp and zell-mcp linked into $bindir"
    case ":$PATH:" in *":$bindir:"*) ;; *) echo "add $bindir to PATH:  export PATH=\"$bindir:\$PATH\"" ;; esac
else
    echo "$what in $dir"
    case ":$PATH:" in *":$dir/bin:"*) ;; *) echo "add $dir/bin to PATH:  export PATH=\"$dir/bin:\$PATH\"" ;; esac
fi
"$dir/bin/zell" doctor >/dev/null 2>&1 || echo "note: \`zell doctor\` reports a problem with the toolchain"
