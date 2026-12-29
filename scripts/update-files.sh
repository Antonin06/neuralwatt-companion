#!/usr/bin/env bash
# Prepares what installed apps read to update themselves: the signed archive and latest.json.
# Usage: scripts/update-files.sh <tag> <folder with the .app.tar.gz and its .sig> <output folder>
set -euo pipefail

tag=$1 bundle=$2 out=$3
repo=https://github.com/Antonin06/neuralwatt-companion
# GitHub renames files whose name contains spaces, which would break the URL below.
archive=Neuralwatt-Companion_universal.app.tar.gz
signature=$(cat "$bundle"/*.app.tar.gz.sig)

# Apps already installed refuse updates signed with another key than theirs.
key_id() { base64 -d | sed -n 2p | base64 -d | head -c 10 | tail -c 8 | xxd -p; }
expected=$(jq -r .plugins.updater.pubkey src-tauri/tauri.conf.json | key_id)
if [ "$(key_id <<<"$signature")" != "$expected" ]; then
  echo "The update is not signed with the key of src-tauri/tauri.conf.json" >&2
  exit 1
fi

mkdir -p "$out"
cp "$bundle"/*.app.tar.gz "$out/$archive"
jq -n --arg version "${tag#v}" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg url "$repo/releases/download/$tag/$archive" --arg signature "$signature" \
  '{$url, $signature} as $mac
   | {$version, pub_date: $date, platforms: {"darwin-aarch64": $mac, "darwin-x86_64": $mac}}' \
  >"$out/latest.json"
