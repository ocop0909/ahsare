#!/usr/bin/env bash
# Builds the Linux release binary so that it also starts on older distributions.
#
#   scripts/build_linux_release.sh OUTPUT_FILE     build, check, write OUTPUT_FILE
#   scripts/build_linux_release.sh --check FILE    only check an existing binary
#
#   AHSARE_GLIBC_FLOOR  oldest glibc the binary must start on (default: 2.17, the oldest
#                       one the Rust standard library supports).
#
# A binary linked the ordinary way asks for the glibc of the machine that built it: the
# 0.4.0-alpha.4 and alpha.5 files were built on Ubuntu 26.04 and needed glibc 2.43, so they
# did not start on Ubuntu 24.04, Debian 12 or anything older. Here the binary is linked
# against the symbol versions of AHSARE_GLIBC_FLOOR with cargo-zigbuild, and the result is
# refused if it still asks for a newer glibc or for a library that is not part of glibc.
#
# The build uses its own target directory: cargo does not relink a binary when only the
# linker changes, so a binary left in `target/` by `cargo test` would be reused as it is.
set -euo pipefail

GLIBC_FLOOR="${AHSARE_GLIBC_FLOOR:-2.17}"
TARGET="x86_64-unknown-linux-gnu"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

fail() {
    echo "Error: $*" >&2
    exit 1
}

# Fails unless FILE needs only glibc libraries and no symbol newer than the floor.
check_binary() {
    local file="$1" symbols needed newest library
    [ -f "$file" ] || fail "$file does not exist"
    symbols="$(objdump -T "$file")" || fail "objdump cannot read $file"
    needed="$(objdump -p "$file" | awk '$1 == "NEEDED" {print $2}')"

    for library in $needed; do
        case "$library" in
            libc.so.6|libm.so.6|libdl.so.2|libpthread.so.0|librt.so.1|ld-linux-x86-64.so.2) ;;
            *) fail "$file needs $library, which is not part of glibc" ;;
        esac
    done

    newest="$(printf '%s\n' "$symbols" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/^GLIBC_//' | sort -uV | tail -n 1)"
    [ -n "$newest" ] || fail "$file names no glibc symbol version; is it a dynamically linked glibc program?"
    if [ "$(printf '%s\n%s\n' "$newest" "$GLIBC_FLOOR" | sort -V | tail -n 1)" != "$GLIBC_FLOOR" ]; then
        echo "Symbols newer than glibc ${GLIBC_FLOOR}:" >&2
        printf '%s\n' "$symbols" \
            | sed -n 's/.*GLIBC_\([0-9][0-9.]*\))\{0,1\} *\([^ ]*\)$/\1 \2/p' \
            | while read -r version name; do
                if [ "$(printf '%s\n%s\n' "$version" "$GLIBC_FLOOR" | sort -V | tail -n 1)" != "$GLIBC_FLOOR" ]; then
                    echo "  GLIBC_${version} ${name}" >&2
                fi
            done
        fail "$file needs glibc ${newest}; the release binary must start on glibc ${GLIBC_FLOOR}"
    fi
    echo "$file: newest glibc symbol version required is ${newest} (floor ${GLIBC_FLOOR})"
}

if [ "${1:-}" = "--check" ]; then
    [ $# -eq 2 ] || fail "usage: build_linux_release.sh --check FILE"
    check_binary "$2"
    exit 0
fi

[ $# -eq 1 ] || fail "usage: build_linux_release.sh OUTPUT_FILE"
OUTPUT="$1"
[ "$(uname -s)-$(uname -m)" = "Linux-x86_64" ] || fail "this script builds on Linux x86_64 only"
for tool in cargo python3 objdump strip; do
    command -v "$tool" >/dev/null 2>&1 || fail "$tool is required"
done

# The two build tools go into a throwaway virtual environment outside the checkout and the
# cargo target directory, so they are neither cached with build output nor seen by git.
TOOLS="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/ahsare-linux-release-tools.XXXXXX")"
trap 'rm -rf "$TOOLS"' EXIT
python3 -m venv "$TOOLS"
"$TOOLS/bin/python" -m pip install --quiet --disable-pip-version-check \
    --require-hashes --only-binary=:all: -r "$ROOT/scripts/linux-release-requirements.txt"

# `strip = false` keeps function names for panic backtraces; the debug sections that come
# with it are removed below, which leaves the same kind of file the ordinary build makes.
TARGET_DIR="$ROOT/target/linux-release"
(
    cd "$ROOT"
    PATH="$TOOLS/bin:$PATH" CARGO_PROFILE_RELEASE_STRIP=false \
        cargo zigbuild --release -p ahsare-cli \
        --target "${TARGET}.${GLIBC_FLOOR}" --target-dir "$TARGET_DIR"
)

mkdir -p "$(dirname "$OUTPUT")"
cp "$TARGET_DIR/$TARGET/release/ahsare" "$OUTPUT"
strip --strip-debug "$OUTPUT"
check_binary "$OUTPUT"
