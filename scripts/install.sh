#!/usr/bin/env bash
# Ahsare CLI installer.
#
#   AHSARE_VERSION      release tag to install (default: latest). Pin it for reproducible
#                       installs, e.g. AHSARE_VERSION=core-v0.4.0-alpha.14.
#   AHSARE_INSTALL_DIR  destination directory (default: ~/.local/bin).
#   AHSARE_RELEASE_BASE_URL  download directory holding the binary and its .sha256 file
#                       (default: the GitHub release for AHSARE_VERSION); for mirrors and tests.
#
# The binary is downloaded over HTTPS into a private staging directory, checked against the
# release's SHA-256 file, smoke-tested, and only then moved into place with an atomic rename.
# An existing installation is kept as `ahsare.previous` and restored if the new binary fails.
set -euo pipefail

AHSARE_VERSION="${AHSARE_VERSION:-latest}"
INSTALL_DIR="${AHSARE_INSTALL_DIR:-${HOME}/.local/bin}"
REPO_URL="https://github.com/ocop0909/ahsare"

fail() {
    echo "Error: $*" >&2
    exit 1
}

echo "=============================================="
echo "Installing Ahsare CLI (${AHSARE_VERSION})"
echo "=============================================="

case "$AHSARE_VERSION" in
    latest) ;;
    *[!A-Za-z0-9._-]*|"")
        fail "AHSARE_VERSION may only contain letters, digits, '.', '_' and '-'"
        ;;
esac

OS="$(uname -s)"
case "$OS" in
    Linux)  PLATFORM="linux" ;;
    Darwin) PLATFORM="macos" ;;
    *)      fail "Unsupported operating system: $OS (on Windows download ahsare-windows-x86_64.exe from ${REPO_URL}/releases)" ;;
esac

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|amd64)  ARCH_STR="x86_64" ;;
    arm64|aarch64) ARCH_STR="arm64" ;;
    *)             fail "Unsupported architecture: $ARCH" ;;
esac

# Only these targets are built and published by the release workflow.
case "${PLATFORM}-${ARCH_STR}" in
    linux-x86_64|macos-arm64) ;;
    *)
        echo "Error: no prebuilt Ahsare binary is published for ${PLATFORM}-${ARCH_STR}." >&2
        echo "Build from source instead:" >&2
        echo "  cargo install --git ${REPO_URL} ahsare-cli" >&2
        exit 1
        ;;
esac

command -v curl >/dev/null 2>&1 || fail "curl is required"
if command -v sha256sum >/dev/null 2>&1; then
    sha256_of() { sha256sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
    sha256_of() { shasum -a 256 "$1" | awk '{print $1}'; }
else
    fail "neither sha256sum nor shasum is available; refusing to install an unverified binary"
fi

if [ "$AHSARE_VERSION" = "latest" ]; then
    BASE_URL="${REPO_URL}/releases/latest/download"
else
    BASE_URL="${REPO_URL}/releases/download/${AHSARE_VERSION}"
fi

BASE_URL="${AHSARE_RELEASE_BASE_URL:-$BASE_URL}"

CLI_BINARY="ahsare-${PLATFORM}-${ARCH_STR}"
CHECKSUM_FILE="${CLI_BINARY}.sha256"

STAGING_DIR="$(mktemp -d)"
STAGED_IN_PLACE=""
cleanup() {
    rm -rf "$STAGING_DIR"
    if [ -n "$STAGED_IN_PLACE" ]; then
        rm -f "$STAGED_IN_PLACE"
    fi
}
trap cleanup EXIT

# HTTPS only; a local directory (file://) is accepted when AHSARE_RELEASE_BASE_URL names one.
PROTOCOLS="=https"
case "${AHSARE_RELEASE_BASE_URL:-}" in
    file://*) PROTOCOLS="=file" ;;
esac
fetch() {
    curl --proto "$PROTOCOLS" --tlsv1.2 -fsSL --retry 3 -o "$2" "$1" \
        || fail "download failed: $1"
}

echo "Downloading ${CLI_BINARY} and ${CHECKSUM_FILE}..."
fetch "${BASE_URL}/${CLI_BINARY}" "${STAGING_DIR}/${CLI_BINARY}"
fetch "${BASE_URL}/${CHECKSUM_FILE}" "${STAGING_DIR}/${CHECKSUM_FILE}"

echo "Verifying SHA-256 checksum..."
EXPECTED_SHA="$(awk 'NR == 1 {print tolower($1)}' "${STAGING_DIR}/${CHECKSUM_FILE}")"
case "$EXPECTED_SHA" in
    *[!0-9a-f]*|"") fail "checksum file ${CHECKSUM_FILE} is malformed" ;;
esac
[ "${#EXPECTED_SHA}" -eq 64 ] || fail "checksum file ${CHECKSUM_FILE} is malformed"
ACTUAL_SHA="$(sha256_of "${STAGING_DIR}/${CLI_BINARY}")"
if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
    fail "SHA-256 mismatch for ${CLI_BINARY}: expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}"
fi
echo "  ${ACTUAL_SHA}  ${CLI_BINARY}"

chmod +x "${STAGING_DIR}/${CLI_BINARY}"

# Refuse to install a binary that cannot even report its version on this machine.
NEW_VERSION="$("${STAGING_DIR}/${CLI_BINARY}" version 2>/dev/null | head -n 1)" \
    || fail "the downloaded binary does not run on this system; nothing was installed"
[ -n "$NEW_VERSION" ] || fail "the downloaded binary printed no version; nothing was installed"

# A pinned tag must install exactly that version: `core-v0.4.0-alpha.14` and `v0.4.0-alpha.14`
# expect `ahsare 0.4.0-alpha.14`, followed by the end of the line or ` (commit ...)`.
if [ "$AHSARE_VERSION" != "latest" ]; then
    EXPECTED_VERSION="${AHSARE_VERSION#core-}"
    EXPECTED_VERSION="${EXPECTED_VERSION#v}"
    case "$NEW_VERSION" in
        "ahsare ${EXPECTED_VERSION}" | "ahsare ${EXPECTED_VERSION} "*) ;;
        *) fail "tag ${AHSARE_VERSION} expects version ${EXPECTED_VERSION}, but the binary reports '${NEW_VERSION}'; nothing was installed" ;;
    esac
fi

mkdir -p "$INSTALL_DIR"
TARGET="${INSTALL_DIR}/ahsare"
BACKUP="${INSTALL_DIR}/ahsare.previous"

# Copy next to the destination first so the final step is a rename on one filesystem:
# an interrupted install never leaves a partially written `ahsare`.
STAGED_IN_PLACE="${INSTALL_DIR}/.ahsare.install.$$"
cp "${STAGING_DIR}/${CLI_BINARY}" "$STAGED_IN_PLACE"
chmod +x "$STAGED_IN_PLACE"

HAD_PREVIOUS=0
if [ -f "$TARGET" ]; then
    cp -p "$TARGET" "$BACKUP"
    HAD_PREVIOUS=1
fi

mv -f "$STAGED_IN_PLACE" "$TARGET"
STAGED_IN_PLACE=""

if ! "$TARGET" version >/dev/null 2>&1; then
    if [ "$HAD_PREVIOUS" -eq 1 ]; then
        mv -f "$BACKUP" "$TARGET"
        fail "the installed binary failed to start; the previous version was restored"
    fi
    rm -f "$TARGET"
    fail "the installed binary failed to start; it was removed"
fi

echo ""
echo "Installed: ${NEW_VERSION}"
echo "Location:  ${TARGET}"
if [ "$HAD_PREVIOUS" -eq 1 ]; then
    echo "Previous binary kept at ${BACKUP} (restore with: mv ${BACKUP} ${TARGET})"
fi
if [ "$AHSARE_VERSION" = "latest" ]; then
    echo "Note: 'latest' moves with every release; set AHSARE_VERSION=<tag> to pin one."
fi
case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *) echo "Add ${INSTALL_DIR} to your PATH to run 'ahsare' directly." ;;
esac
echo ""
echo "Quick start commands:"
echo "  ahsare --help"
echo "  ahsare repl"
echo "  ahsare bench"
echo ""
