#!/usr/bin/env bash
# A fixed synthetic domain change. Report both the new and the old test set.
set -euo pipefail
cli=$(command -v "$1")
case "$cli" in
    /*) ;;
    *) cli="$PWD/$cli" ;;
esac
cd "$(dirname "$0")/../examples/ai"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
run() {
    PATH=/nonexistent AHSARE_PYTHON=0 "$cli" run --interp --no-return-value "$@"
}
adapt() {
    bash ../../scripts/adapt.sh "$cli" "$dir/base" "$@"
}
run data_check.ahs corpus/train.txt corpus/shipping.txt corpus/shipping_test.txt
for seed in 123 456 789; do
    echo "seed $seed"
    run session.ahs start corpus/train.txt 64 48 "$seed" 48 |
        run session.ahs export >"$dir/base"
    adapt fit corpus/shipping.txt 5 134217728 >"$dir/head"
    adapt fit corpus/shipping.txt 5 0 >"$dir/plain"
    cmp "$dir/head" "$dir/plain"
    wc -c "$dir/base" "$dir/head"
    for test in shipping_test test; do
        echo "$test"
        adapt score "$dir/head" corpus/train.txt corpus/shipping.txt "corpus/$test.txt"
    done
    adapt generate "$dir/head" 'kargo ' 32
done
