#!/usr/bin/env bash
# The model and metrics live in .ahs. This script checks the command boundary.
set -euo pipefail
cli=$(command -v "${1:-ahsare}")
case "$cli" in
    /*) ;;
    *) cli="$PWD/$cli" ;;
esac
cd "$(dirname "$0")/../examples/ai"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
run() {
    PATH=/nonexistent AHSARE_PYTHON=0 "$cli" run --interp --no-return-value "$@"
}
reject() {
    local reason=$1
    shift
    if run "$@" >"$scratch/out" 2>"$scratch/error"; then
        echo "Unexpected success for $*" >&2
        exit 1
    fi
    grep -Fq "$reason" "$scratch/error" || { cat "$scratch/error" >&2; exit 1; }
}
for program in verify train predict evaluate lm_train lm_eval lm_score lm_generate scale_probe session data_check transfer adapt adapt_test; do
    PATH=/nonexistent AHSARE_PYTHON=0 "$cli" check "$program.ahs"
done
run verify.ahs | tee "$scratch/grad"
grep -qx 'xor 4/4' "$scratch/grad"
model="$scratch/model.json"
run train.ahs turkish.txt >"$model"
run train.ahs turkish.txt >"$scratch/repeat"
cmp "$model" "$scratch/repeat"
run evaluate.ahs "$model" turkish.txt test.txt | tee "$scratch/eval"
grep -qx 'held_out 3 3' "$scratch/eval"
test "$(run predict.ahs "$model" ben şimdi)" = gelirim
# Same inputs, vocabulary and seed. The new labels depend on word two.
run train.ahs labels.txt >"$scratch/control"
test "$(run predict.ahs "$scratch/control" ben şimdi)" = gelir
reject 'unknown word' predict.ahs "$model" bilinmeyen şimdi
reject 'training pair in test data' evaluate.ahs "$model" turkish.txt turkish.txt
printf 'iki sözcük\n' >"$scratch/bad"
reject 'expected three words' train.ahs "$scratch/bad"
printf '{"format":"old"}\n' >"$scratch/bad"
reject 'unknown checkpoint version' predict.ahs "$scratch/bad" ben şimdi
printf '{"format":"ahsare.next-word.v1","terms":[],"weights":[]}\n' >"$scratch/bad"
reject 'bad model layout' predict.ahs "$scratch/bad" ben şimdi

# Ahsare-only learning experiments. The longer training comparison also
# runs in the optimized GitHub Linux test job.
for suite in tensors_test optim_test codec_test lm_test sampling_test execution_test signals_test controls decisions_test; do
    run "$suite.ahs"
done
if [[ "${GITHUB_WORKFLOW:-}" == Dev || "${FULL_AI:-0}" == 1 ]]; then
    bash ../../scripts/check_training.sh "$cli" 8
    bash ../../scripts/check_adapt.sh "$cli"
    run data_check.ahs corpus/train.txt corpus/validation.txt corpus/test.txt
    run lm_eval.ahs lm_train.txt lm_test.txt 6
    run lm_eval.ahs lm_train.txt lm_test.txt 24
    run lm_train.ahs lm_train.txt 789 >"$scratch/lm"
    run lm_score.ahs "$scratch/lm" lm_train.txt lm_test.txt
    reject "overlapping documents" lm_score.ahs "$scratch/lm" lm_train.txt lm_train.txt
    run lm_generate.ahs "$scratch/lm" 'ışıl ' 20 | grep -qx 'ışıl eve gitti'
    reject 'axis mismatch' tensors_test.ahs axis
    reject 'axis mismatch' tensors_test.ahs shape
    reject 'bias width mismatch' tensors_test.ahs bias
    reject 'head width' lm_test.ahs invalid
    reject 'E_NO_CONTINUATION' sampling_test.ahs invalid
    reject E_F32_OVERFLOW execution_test.ahs overflow
    reject E_DEVICE_UNAVAILABLE execution_test.ahs gpu
    reject E_TRUNCATED io_test.ahs short
    reject E_PROVENANCE io_test.ahs metadata
    reject E_NUMBER io_test.ahs number
    reject E_DUPLICATE io_test.ahs duplicate
    reject E_SIZE io_test.ahs oversize
    run benchmark.ahs "$scratch/lm" lm_test.txt
fi
