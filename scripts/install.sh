#!/usr/bin/env bash
set -euo pipefail

echo "=============================================="
echo "Installing Ahsare CLI (v0.2.0-alpha)"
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

INSTALL_DIR="${HOME}/.local/bin"
mkdir -p "$INSTALL_DIR"

BASE_URL="https://github.com/ocop0909/ahsare/releases/latest/download"
CLI_BINARY="ahsare-${PLATFORM}-${ARCH_STR}"

echo "Downloading ${CLI_BINARY}..."
curl -fsSL -o "${INSTALL_DIR}/ahsare" "${BASE_URL}/${CLI_BINARY}"
chmod +x "${INSTALL_DIR}/ahsare"

echo ""
echo "Ahsare CLI installed successfully to ${INSTALL_DIR}/ahsare!"
echo "Make sure ${INSTALL_DIR} is in your PATH."
echo ""
echo "Quick start commands:"
echo "  ahsare --help"
echo "  ahsare repl"
echo "  ahsare bench"
echo ""
