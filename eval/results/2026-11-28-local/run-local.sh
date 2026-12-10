#!/bin/sh
# Local models, one run per language and task; phases per model (no model swaps), several
# harness processes per phase against the server's slots. Already finished runs are kept.
cd "$(dirname "$0")/../../.."
S=${SCRATCH:?set SCRATCH to a working directory}
D=local:devstral-small-2
Q=local:qwen3.6-35b-a3b:nothink
# part ARGS...: one harness process into a fresh directory, then copy its JSON files into local-A
part() {
    tmp=$(mktemp -d -p "$S")
    nix shell nixpkgs#python3 -c python3 eval/run.py --out "$tmp/r" "$@" >> "$S/local-A.log" 2>&1
    cp "$tmp"/r/*.json "$S/local-A"/ 2>/dev/null
    rm -rf "$tmp"
}
# phase 1: devstral, 3 at a time (its 32k context is shared by the slots)
part --model $D --lang dif --task cinema --task records &
part --model $D --lang dif --task wordcount &
part --model $D --lang python --task cinema --task records --task vending --task wordcount &
wait
echo "phase 1 done"
# phase 2: qwen without reasoning, 4 at a time
part --model $Q --lang dif --task calc --task cinema --task records &
part --model $Q --lang dif --task vending --task wordcount &
part --model $Q --lang python --task calc --task cinema --task records &
part --model $Q --lang python --task vending --task wordcount &
wait
echo "phase 2 done"
