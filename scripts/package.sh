#!/usr/bin/env bash
# Packages a release build into dist/rpbot-<version>-<target>.tar.gz plus a .sha256 file.
# Usage: scripts/package.sh <target> <version>
set -euo pipefail

target="$1"
version="$2"
name="rpbot-${version}-${target}"

rm -rf "dist/${name}"
mkdir -p "dist/${name}"
cp "target/${target}/release/rpbot" LICENSE README.md config.example.toml .env.example "dist/${name}/"
cp -r deploy "dist/${name}/"
cp scripts/update.sh "dist/${name}/deploy/"
tar -C dist -czf "dist/${name}.tar.gz" "${name}"
rm -rf "dist/${name}"
(cd dist && sha256sum "${name}.tar.gz" > "${name}.tar.gz.sha256")
echo "created dist/${name}.tar.gz"
