#!/usr/bin/env bash
# End-to-end tests with GitHub's interpreter. No compiler or network.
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
reject() {
    local reason=$1
    shift
    if "$@" >"$dir/out" 2>"$dir/err"; then
        echo "accepted invalid input: $*" >&2
        exit 1
    fi
    grep -Fq "$reason" "$dir/err" || { head -c 720 "$dir/err" >&2; exit 1; }
}
run adapt_test.ahs
reject E_PATCH_SHAPE run adapt_test.ahs shape
reject E_PATCH_FORMAT run adapt_test.ahs format
reject E_BUDGET run adapt_test.ahs budget
reject E_EPOCHS run adapt_test.ahs epochs
reject E_WIDTH run session.ahs plan lm_train.txt 796 16 789
run session.ahs plan lm_train.txt 792 16 789 | grep '"parameters":10069488'
run session.ahs start lm_train.txt 8 4 789 4 | run session.ahs export >"$dir/base"
cp "$dir/base" "$dir/original"
run session.ahs generate 'ışıl ' 20 <"$dir/base" >"$dir/before"
adapt fit lm_train.txt 3 65536 >"$dir/patch"
adapt fit lm_train.txt 3 0 >"$dir/no-cache"
cmp "$dir/patch" "$dir/no-cache"
adapt score "$dir/patch" lm_train.txt lm_train.txt lm_test.txt
adapt generate "$dir/patch" 'ışıl ' 20 >"$dir/generated"
test -s "$dir/generated"
reject 'overlapping documents' adapt score "$dir/patch" lm_train.txt lm_train.txt lm_train.txt
reject E_DATA_MISMATCH adapt score "$dir/patch" lm_train.txt lm_test.txt lm_test.txt
cmp "$dir/base" "$dir/original"
run session.ahs generate 'ışıl ' 20 <"$dir/base" >"$dir/after"
cmp "$dir/before" "$dir/after"
run session.ahs start lm_train.txt 8 4 123 4 | run session.ahs export >"$dir/base"
reject E_PATCH_BASE adapt generate "$dir/patch" 'ışıl ' 20
