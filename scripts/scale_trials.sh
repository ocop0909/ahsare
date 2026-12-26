#!/usr/bin/env bash
# Run a fixed training comparison. Only the trajectories and test metrics
# are printed. The temporary model files are deleted on exit.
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
trial() {
    local width=$1 steps=$2
    run session.ahs plan corpus/train.txt "$width" "$steps" 789
    run session.ahs start corpus/train.txt "$width" "$steps" 789 "$steps" >"$work/full"
    run session.ahs export <"$work/full" >"$work/weights"
    run session.ahs score corpus/train.txt corpus/validation.txt <"$work/weights"
    run session.ahs score corpus/train.txt corpus/test.txt <"$work/weights"
    run session.ahs generate 'deniz ' 26 <"$work/weights"
    wc -c "$work/full" "$work/weights"
}
run data_check.ahs corpus/train.txt corpus/validation.txt corpus/test.txt
for width in 8 64 384; do
    trial "$width" 48
done
# Separate, longer follow-up after the initial one-epoch experiment.
trial 64 576
