#!/usr/bin/env bash
# Stop before the parent decides, leaving the ending for the film.
set -euo pipefail
cd "$(dirname "$0")"
ffmpeg -v error -y -i film.mp4 -an -filter_complex \
"fps=10,select='between(t,1.4,3.7)+between(t,5.2,7.0)+between(t,8.8,10.6)+between(t,12.9,15.4)+between(t,17.2,19.3)',setpts=N/(10*TB),scale=880:-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" \
-loop 0 preview.gif
