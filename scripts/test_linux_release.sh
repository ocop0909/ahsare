#!/usr/bin/env bash
# Starts the Linux release binary inside older distributions and compares what it prints.
#
#   scripts/test_linux_release.sh BINARY
#
#   AHSARE_OLD_LINUX_IMAGES  container images to run in, separated by spaces (default: one
#                            image for each glibc from 2.17 to 2.39, see below).
#
# In every image the binary must report its version, run the general-purpose examples with
# the interpreter and one of them with the JIT, and print byte for byte what it prints on
# this machine. An image that cannot be pulled or a binary that does not start fails the
# script; nothing is skipped. The containers get no network.
set -euo pipefail

fail() {
    echo "Error: $*" >&2
    exit 1
}

[ $# -eq 1 ] || fail "usage: test_linux_release.sh BINARY"
[ -f "$1" ] || fail "$1 does not exist"
command -v docker >/dev/null 2>&1 || fail "docker is required"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"

# glibc 2.17, 2.28, 2.31, 2.35 and 2.39.
IMAGES="${AHSARE_OLD_LINUX_IMAGES:-centos:7 almalinux:8 debian:11 ubuntu:22.04 ubuntu:24.04}"

# What the container runs; the same commands produce the expected output on this machine.
read -r -d '' COMMANDS <<'SCRIPT' || true
set -eu
"$AHSARE" version
"$AHSARE" run --no-return-value "$EXAMPLES/word_freq.ahs"
"$AHSARE" run --no-return-value "$EXAMPLES/finance_units.ahs"
"$AHSARE" run --no-return-value "$EXAMPLES/fib_native.ahs"
"$AHSARE" run --require-jit --no-return-value "$EXAMPLES/fib_native.ahs"
SCRIPT

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

AHSARE="$BINARY" EXAMPLES="$ROOT/examples" sh -c "$COMMANDS" > "$WORK/expected.txt" 2> "$WORK/expected.err" \
    || { cat "$WORK/expected.err" >&2; fail "the binary does not run on this machine"; }
[ -s "$WORK/expected.txt" ] || fail "the binary printed nothing on this machine"
echo "On this machine: $(head -n 1 "$WORK/expected.txt")"

for image in $IMAGES; do
    echo "=== ${image}"
    docker run --rm --network none "$image" sh -c 'ldd --version 2>&1 | head -n 1' \
        || fail "cannot start a container from ${image}"
    if ! docker run --rm --network none \
        -v "$BINARY:/opt/ahsare/ahsare:ro" -v "$ROOT/examples:/opt/ahsare/examples:ro" \
        -e AHSARE=/opt/ahsare/ahsare -e EXAMPLES=/opt/ahsare/examples \
        "$image" sh -c "$COMMANDS" > "$WORK/actual.txt" 2> "$WORK/actual.err"; then
        cat "$WORK/actual.err" >&2
        fail "the binary does not run on ${image}"
    fi
    if ! cmp -s "$WORK/expected.txt" "$WORK/actual.txt"; then
        diff "$WORK/expected.txt" "$WORK/actual.txt" >&2 || true
        fail "the binary prints something else on ${image}"
    fi
    echo "ok: $(wc -l < "$WORK/actual.txt" | tr -d ' ') lines, identical to this machine"
done
echo "The binary runs on: ${IMAGES}"
