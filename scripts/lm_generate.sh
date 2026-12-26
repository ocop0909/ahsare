#!/usr/bin/env bash
# Bound the file read before the interpreter parses the checkpoint.
set -euo pipefail
if [[ $# != 4 ]]; then
    echo 'expected CLI CHECKPOINT PROMPT LIMIT' >&2
    exit 2
fi
cli=$(command -v "$1")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
LC_ALL=C head -c 262145 <"$2" >"$tmp/model"
if [[ $(wc -c <"$tmp/model") -gt 262144 ]]; then
    echo 'E_SIZE' >&2
    exit 1
fi
program="$(dirname "$0")/../examples/ai/lm_generate.ahs"
PATH=/nonexistent AHSARE_PYTHON=0 "$cli" run --interp --no-return-value "$program" "$tmp/model" "$3" "$4"
