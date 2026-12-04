#!/usr/bin/env bash
# Regenerate public/data/manifest.json from the ktpm-<region>.json files present.
# Usage: scripts/update-manifest.sh [data-dir]
set -euo pipefail
export LC_ALL=C
dir=${1:-"$(dirname "$0")/../public/data"}
shopt -s nullglob
files=("$dir"/ktpm-*.json)
(( ${#files[@]} )) || { echo "no ktpm-*.json in $dir" >&2; exit 1; }
regions=()
for f in "${files[@]}"; do
    r=${f##*/ktpm-}; regions+=("\"${r%.json}\"")
done
# Snapshot time = newest file's mtime, UTC.
newest=$(stat -c %Y "${files[@]}" | sort -n | tail -1)
generated=$(date -u -d "@$newest" +%Y-%m-%dT%H:%MZ)
printf '{\n  "generated": "%s",\n  "regions": [%s]\n}\n' "$generated" "$(IFS=,; echo "${regions[*]}" | sed 's/,/, /g')" > "$dir/manifest.json"
cat "$dir/manifest.json"
