#!/usr/bin/env bash
# The shell handles file identity. All training and scoring are in Ahsare.
set -euo pipefail
if (( $# < 4 )); then
    echo 'expected CLI BASE fit|score|generate ...' >&2
    exit 2
fi
cli=$(command -v "$1")
base=$2
shift 2
case "$1" in
    score|generate)
        if (( $(wc -c <"$2") > 4194304 )); then echo E_PATCH_SIZE >&2; exit 1; fi ;;
    fit) ;;
    *) echo 'expected fit, score or generate' >&2; exit 2 ;;
esac
if command -v sha256sum >/dev/null; then
    digest=$(sha256sum <"$base")
else
    digest=$(shasum -a 256 <"$base")
fi
program="$(dirname "$0")/../examples/ai/adapt.ahs"
PATH=/nonexistent AHSARE_PYTHON=0 "$cli" run --interp --no-return-value "$program" -- "${digest%% *}" "$@" <"$base"
