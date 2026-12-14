#!/usr/bin/env bash
# Keep the checked-in film intact, and copy its credited audio without encoding it again.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p build
node film.cjs render
ffmpeg -v error -y -i build/silent.mp4 -i film.mp4 -map 0:v:0 -map 1:a:0 \
  -map_metadata 1 -c copy -movflags +faststart build/film.mp4
node verify.cjs build/film.mp4
