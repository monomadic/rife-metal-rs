#!/bin/bash
# Run from repository root after building both release examples.
set -eu
export RIFE_METAL_RESOURCES=${RIFE_METAL_RESOURCES:-"$PWD/target/release"}
out=${1:?provide a fresh output directory}
mkdir "$out"
for round in 1 2 3; do
  modes="bare step plugin"
  if [ "$round" = 2 ]; then modes="step plugin bare"; fi
  if [ "$round" = 3 ]; then modes="plugin bare step"; fi
  for width in 1920 3840; do
    for tier in hq balanced fast; do
      for phases in 1 3; do
        for mode in $modes; do
          exe=target/release/examples/profile
          if [ "$mode" = plugin ]; then exe=abner-plugins/rife-metal/target/release/examples/profile_plugin; fi
          file="$out/$width-$tier-$phases-$mode-$round"
          echo "$file"
          /usr/bin/time -l "$exe" "$width" "$tier" "$phases" 8 "$mode" >"$file" 2>"$file.time"
        done
      done
    done
  done
  /usr/bin/time -l target/release/examples/profile 1920 hq 1 8 split >"$out/1920-hq-1-split-$round" 2>"$out/1920-hq-1-split-$round.time"
done
for i in 0 1 2 3 4; do
  target/release/examples/stagebreak "$i" >"$out/stage-$i.log"
done
for width in 1920 3840; do
  for tier in hq balanced fast; do
    RIFE_PROFILE_MEMORY=1 target/release/examples/profile "$width" "$tier" 1 4 bare >"$out/memory-$width-$tier"
  done
done
