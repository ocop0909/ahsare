#!/usr/bin/env bash
# End-to-end scale exercise. Allow 3 GiB of temporary disk and use only
# a trusted Ahsare interpreter. The checkpoint files stay out of Git.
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
session() {
    run session.ahs "$@"
}
run scale_probe.ahs 792
session plan lm_train.txt 792 4 789 | grep '"parameters":10069488'
session start lm_train.txt 792 4 789 2 >"$dir/half"
session resume lm_train.txt 2 <"$dir/half" >"$dir/resumed"
session start lm_train.txt 792 4 789 4 >"$dir/direct"
cmp "$dir/resumed" "$dir/direct"
echo 'resume exact 2+2=4'
session export <"$dir/resumed" >"$dir/base"
session score lm_train.txt lm_test.txt <"$dir/base"
bash ../../scripts/adapt.sh "$cli" "$dir/base" fit lm_train.txt 3 16777216 >"$dir/head"
bash ../../scripts/adapt.sh "$cli" "$dir/base" score "$dir/head" lm_train.txt lm_train.txt lm_test.txt
wc -c "$dir/resumed" "$dir/base" "$dir/head"
(( $(wc -c <"$dir/head") * 100 < $(wc -c <"$dir/base") ))
