#!/usr/bin/env bash
# End-to-end test of the public session commands. The checkpoint is local
# to this test. Never append to, or overwrite, the state being resumed.
set -euo pipefail
cli=$(command -v "$1")
case "$cli" in
    /*) ;;
    *) cli="$PWD/$cli" ;;
esac
width=${2:-8}
mode=${3:-cpu}
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$(dirname "$0")/../examples/ai"
args=(run --interp --no-return-value)
case "$mode" in
    gpu) args+=(--gpu-matmul) ;;
    cpu) ;;
    *) exit 2 ;;
esac
run() {
    PATH=/nonexistent AHSARE_PYTHON=0 "$cli" "${args[@]}" session.ahs "$@"
}
reject() {
    local reason=$1
    shift
    if run "$@" >"$dir/out" 2>"$dir/err"; then
        echo "accepted invalid input: $*" >&2
        exit 1
    fi
    grep -Fq "$reason" "$dir/err" || { head -c 1024 "$dir/err" >&2; exit 1; }
}
echo "model training width=$width backend=$mode"
run plan lm_train.txt "$width" 16 789
run start lm_train.txt "$width" 16 789 8 >"$dir/first"
run score lm_train.txt lm_test.txt <"$dir/first"
run resume lm_train.txt 8 <"$dir/first" >"$dir/resumed"
run export <"$dir/resumed" >"$dir/weights"
run score lm_train.txt lm_test.txt <"$dir/weights"
run generate 'ışıl ' 20 <"$dir/weights"
run start lm_train.txt "$width" 16 789 16 >"$dir/direct"
cmp "$dir/direct" "$dir/resumed"
echo 'resume exact 8+8=16'
wc -c "$dir/resumed" "$dir/weights"
if [[ $width == 8 ]]; then
    reject E_WEIGHTS_ONLY resume lm_train.txt 1 <"$dir/weights"
    reject E_SCHEDULE resume lm_train.txt 1 <"$dir/resumed"
    reject E_DATA_MISMATCH resume lm_test.txt 1 <"$dir/first"
    sed '2d' "$dir/first" >"$dir/bad"
    reject E_RECORD_ORDER export <"$dir/bad"
    sed '$d' "$dir/first" >"$dir/bad"
    reject E_TRUNCATED export <"$dir/bad"
    { cat "$dir/first"; echo '[]'; } >"$dir/bad"
    reject E_EXTRA_RECORD export <"$dir/bad"
    sed '2c\
[0,0,[[1.0]]]' "$dir/first" >"$dir/bad"
    reject E_SHAPE export <"$dir/bad"
    sed '$s/"end"/"bad"/' "$dir/first" >"$dir/bad"
    reject E_FOOTER export <"$dir/bad"
    reject E_WIDTH plan lm_train.txt 385 16 789
    reject E_PLAN plan lm_train.txt 8 0 789
    reject E_PLAN plan lm_train.txt 8 16 0
fi
