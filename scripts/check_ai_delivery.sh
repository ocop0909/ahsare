#!/usr/bin/env bash
# Run only a GitHub-built interpreter in the measured subprocesses. No builds.
set -euo pipefail
cli=$(command -v "${1:-ahsare}")
case "$cli" in
    /*) ;;
    *) cli="$PWD/$cli" ;;
esac
trace=$(command -v strace)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$(dirname "$0")/../examples/ai"
cp network.ahs tensor.ahs attention.ahs autodiff.ahs codec.ahs optim.ahs \
   transformer.ahs model_io.ahs lm_{train,eval,generate,score}.ahs lm_{train,test}.txt \
   lm_train.txt.meta.json "$dir"
cd "$dir"
run() {
    env -i AHSARE_PYTHON=0 PATH=/nonexistent "$trace" -f -qq -e signal=none \
        -e trace=%network,execve -o "$1.trace" "$cli" run --interp --no-return-value "$@"
    test "$(grep -c 'execve(' "$1.trace")" = 1
    if grep -v 'execve(' "$1.trace" >&2; then exit 1; fi
}
run lm_train.ahs lm_train.txt 789 >model.json
run lm_eval.ahs lm_train.txt lm_test.txt 6
run lm_score.ahs model.json lm_train.txt lm_test.txt
run lm_generate.ahs model.json 'ışıl ' 20 | tee result.txt
grep -qx 'ışıl eve gitti' result.txt
wc -l ./*.trace
