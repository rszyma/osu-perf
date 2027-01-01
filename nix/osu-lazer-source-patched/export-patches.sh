#!/usr/bin/env bash
# Writes the commits of the branches frame-log and frame-log+perf-patches as patches/<repo>/{frame-log,perf}/*.patch.
# Usage: export-patches.sh <clone of osu> <clone of osu-framework>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

export_range() { # <clone> <repo> <dir> <range>
  local out=$here/patches/$2/$3
  mkdir -p "$out"
  git -C "$here" rm -rq --cached --ignore-unmatch "$out"
  for old in "$out"/*.patch; do [ ! -e "$old" ] || rm "$old"; done
  git -C "$1" format-patch -q -N --no-signature --no-renames \
    --src-prefix="a/$2/" --dst-prefix="b/$2/" -o "$out" "$4"
  git -C "$here" add "$out"
}

for arg in "$1:osu" "$2:osu-framework"; do
  clone=${arg%:*} repo=${arg##*:}
  base=$(git -C "$clone" describe --tags --abbrev=0 frame-log)
  git -C "$clone" merge-base --is-ancestor frame-log frame-log+perf-patches
  echo "$repo: based on $base"
  export_range "$clone" "$repo" frame-log "$base..frame-log"
  export_range "$clone" "$repo" perf "frame-log..frame-log+perf-patches"
done
