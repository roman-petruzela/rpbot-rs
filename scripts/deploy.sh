#!/usr/bin/env bash
# Updates the bot on a remote machine over ssh (the service must already be set up, see README).
# Usage: scripts/deploy.sh user@host [--version vX.Y.Z]   install a GitHub release (default: latest)
#        scripts/deploy.sh user@host --local <target>     build <target> here and upload the binary
# The remote user needs passwordless sudo.
set -euo pipefail

host="${1:?usage: deploy.sh user@host [--version vX.Y.Z | --local <target>]}"
shift
here="$(dirname "$0")"

if [ "${1:-}" = "--local" ]; then
    target="${2:?--local needs a target, e.g. aarch64-unknown-linux-musl}"
    cargo build --release --locked --target "$target"
    remote="/tmp/rpbot.upload"
    scp "target/$target/release/rpbot" "$host:$remote"
    ssh "$host" "sudo sh -s -- --binary $remote; rm -f $remote" < "$here/update.sh"
else
    ssh "$host" "sudo sh -s -- $*" < "$here/update.sh"
fi
