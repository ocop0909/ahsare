#!/usr/bin/env bash
# Score the fixed 12-epoch setting on different sentences, for every seed.
set -euo pipefail
cli=$(command -v "$1")
case "$cli" in
    /*) ;;
    *) cli="$PWD/$cli" ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$(dirname "$0")/../examples/ai"
run() {
    PATH=/nonexistent AHSARE_PYTHON=0 "$cli" run --interp --no-return-value "$@"
}
run data_check.ahs corpus/train.txt corpus/validation.txt corpus/transfer.txt
for seed in 123 456 789; do
    run session.ahs start corpus/train.txt 64 576 "$seed" 576 >"$work/full"
    run session.ahs export <"$work/full" >"$work/weights"
    run transfer.ahs corpus/train.txt corpus/test.txt <"$work/weights"
    run transfer.ahs corpus/train.txt corpus/transfer.txt <"$work/weights"
done
