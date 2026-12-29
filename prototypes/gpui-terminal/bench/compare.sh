#!/bin/sh
# Alternates both apps until each has 3 runs with a visible window (max 7 tries each).
# usage: compare.sh <gpui binary> <tauri bench binary> <work dir>
here=$(dirname "$0"); mkdir -p "$3"; rm -f "$3"/valid-*.json
try=0
while [ $try -lt 7 ]; do
  try=$((try + 1))
  for app in gpui tauri; do
    [ "$(ls "$3"/valid-$app-*.json 2>/dev/null | wc -l)" -ge 3 ] && continue
    [ $app = gpui ] && bin=$1 || bin=$2
    if python3 "$here/run.py" $app "$bin" "$3" > "$3/last.json" && grep -q '"valid": true' "$3/last.json"; then
      mv "$3/last.json" "$3/valid-$app-$try.json"
    fi
  done
done
cat "$3"/valid-*.json
