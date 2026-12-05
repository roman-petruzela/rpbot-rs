#!/bin/sh
# Installs or updates /usr/local/bin/rpbot from the latest GitHub release and restarts the service.
# Run as root on the machine that runs the bot (POSIX sh, needs curl, tar, sha256sum).
# Usage: update.sh [--version vX.Y.Z] [--binary FILE]
#   --binary installs a local file instead of downloading (used by deploy.sh --local).
set -eu

REPO=roman-petruzela/rpbot-rs
DEST=/usr/local/bin/rpbot
version=
binary=

while [ $# -gt 0 ]; do
    case "$1" in
        --version) version="$2"; shift 2 ;;
        --binary) binary="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ -z "$binary" ]; then
    case "$(uname -m)" in
        aarch64|arm64) target=aarch64-unknown-linux-musl ;;
        x86_64) target=x86_64-unknown-linux-gnu ;;
        *) echo "no release build for $(uname -m)" >&2; exit 1 ;;
    esac
    if [ -z "$version" ]; then
        version=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
            | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p')
        [ -n "$version" ] || { echo "cannot find the latest release" >&2; exit 1; }
    fi
    name="rpbot-$version-$target"
    echo "downloading $name"
    base="https://github.com/$REPO/releases/download/$version"
    curl -fsSL -o "$tmp/$name.tar.gz" "$base/$name.tar.gz"
    curl -fsSL -o "$tmp/$name.tar.gz.sha256" "$base/$name.tar.gz.sha256"
    (cd "$tmp" && sha256sum -c "$name.tar.gz.sha256")
    tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
    binary="$tmp/$name/rpbot"
fi

[ -f "$DEST" ] && cp -p "$DEST" "$DEST.prev"
# install to a temp name first: replacing a running binary in place fails with "text file busy"
install -m 755 "$binary" "$DEST.new"
mv "$DEST.new" "$DEST"
echo "installed $DEST (previous version kept as $DEST.prev)"

if [ -d /run/systemd/system ]; then
    systemctl restart rpbot
elif command -v rc-service >/dev/null 2>&1; then
    rc-service rpbot restart
else
    echo "no supported service manager found, restart rpbot yourself"
fi
