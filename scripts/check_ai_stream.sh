#!/usr/bin/env bash
# Numbered ASCII rows, 65,536 bytes including LF. No 1 GiB temporary file.
set -euo pipefail
cli=$(command -v "${1:-ahsare}")
LC_ALL=C awk 'BEGIN{for(i=0;i<16384;i++) printf "%08d%65527s\n",i,""}' |
  /usr/bin/time -f 'max_rss_kib %M' env -i PATH=/nonexistent AHSARE_PYTHON=0 \
    "$cli" run --interp --no-return-value "$(dirname "$0")/../examples/ai/stream.ahs" 16384 65536
