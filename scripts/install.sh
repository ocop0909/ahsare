#!/usr/bin/env bash
set -euo pipefail

AHSARE_VERSION="${AHSARE_VERSION:-latest}"

echo "=============================================="
echo "Installing Ahsare CLI (${AHSARE_VERSION})"
echo "=============================================="

OS="$(uname -s)"
case "$OS" in
    Linux)
        PLATFORM="linux"
        ;;
    Darwin)
        PLATFORM="macos"
        ;;
    *)
        echo "Error: Unsupported operating system: $OS"
        exit 1
        ;;
esac

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|amd64)
        ARCH_STR="x86_64"
        ;;
    arm64|aarch64)
        ARCH_STR="arm64"
        ;;
    *)
        echo "Error: Unsupported architecture: $ARCH"
        exit 1
        ;;
esac

if [ "$AHSARE_VERSION" = "latest" ]; then
    BASE_URL="https://github.com/ocop0909/ahsare/releases/latest/download"
else
    BASE_URL="https://github.com/ocop0909/ahsare/releases/download/${AHSARE_VERSION}"
fi

CLI_BINARY="ahsare-${PLATFORM}-${ARCH_STR}"
CHECKSUM_FILE="${CLI_BINARY}.sha256"

STAGING_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGING_DIR"' EXIT

echo "Downloading ${CLI_BINARY} and ${CHECKSUM_FILE}..."
curl -fsSL -o "${STAGING_DIR}/${CLI_BINARY}" "${BASE_URL}/${CLI_BINARY}"
curl -fsSL -o "${STAGING_DIR}/${CHECKSUM_FILE}" "${BASE_URL}/${CHECKSUM_FILE}"

echo "Verifying SHA-256 checksum..."
(
    cd "$STAGING_DIR"
    case "$PLATFORM" in
        linux)
            sha256sum -c "$CHECKSUM_FILE"
            ;;
        macos)
            shasum -a 256 -c "$CHECKSUM_FILE"
            ;;
    esac
)

chmod +x "${STAGING_DIR}/${CLI_BINARY}"

INSTALL_DIR="${HOME}/.local/bin"
mkdir -p "$INSTALL_DIR"
mv -f "${STAGING_DIR}/${CLI_BINARY}" "${INSTALL_DIR}/ahsare"

echo ""
echo "Ahsare CLI installed successfully to ${INSTALL_DIR}/ahsare!"
echo "Make sure ${INSTALL_DIR} is in your PATH."
echo ""
echo "Quick start commands:"
echo "  ahsare --help"
echo "  ahsare repl"
echo "  ahsare bench"
echo ""
