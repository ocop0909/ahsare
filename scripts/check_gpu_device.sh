#!/usr/bin/env bash
# Compare the same deterministic input and packed weights to the CPU.
# Missing hardware is reported explicitly, never counted as a GPU pass.
set -euo pipefail
cli=$1
if [[ -f "$cli.exe" ]]; then cli="$cli.exe"; fi
run() { "$cli" gpu-bench --batch 2 --dim 64 --hidden 96 "$@"; }
result=$(run)
printf '%s\n' "$result"
case "$result" in
    *IntegratedGpu*|*DiscreteGpu*)
        strict=$(run --require-gpu)
        grep -Fq 'numeric verification: PASSED' <<<"$strict"
        echo 'HARDWARE_COMPARISON=passed' ;;
    *'numeric verification: SKIPPED'*|*'Adapter type:'*)
        if strict=$(run --require-gpu 2>&1); then
            echo 'Unexpected hardware success' >&2
            exit 1
        fi
        printf '%s\n' "$strict"
        grep -Eq 'E_DEVICE_UNAVAILABLE|no GPU adapter available' <<<"$strict"
        echo 'HARDWARE_COMPARISON=unavailable' ;;
    *) exit 1 ;;
esac
