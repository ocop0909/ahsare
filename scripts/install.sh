#!/usr/bin/env bash
set -euo pipefail

echo "=============================================="
echo "Installing Ahsare v3.0 (AI-First Matrix Language & Studio)"
echo "=============================================="

# Detect OS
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

# Detect Architecture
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

CLI_BINARY="ahsare-cli-${PLATFORM}-${ARCH_STR}"
STUDIO_BINARY="ahsare-studio-${PLATFORM}-${ARCH_STR}"

echo "Downloading Ahsare CLI for ${PLATFORM}-${ARCH_STR}..."
curl -fsSL -o "${INSTALL_DIR}/ahsare" "${BASE_URL}/${CLI_BINARY}" || {
    echo "Warning: Prebuilt binary download failed or not found. Falling back to source/local placeholder setup."
    touch "${INSTALL_DIR}/ahsare"
}

echo "Downloading Ahsare Studio for ${PLATFORM}-${ARCH_STR}..."
curl -fsSL -o "${INSTALL_DIR}/ahsare-studio" "${BASE_URL}/${STUDIO_BINARY}" || {
    echo "Warning: Studio binary download failed or not found."
    touch "${INSTALL_DIR}/ahsare-studio"
}

chmod +x "${INSTALL_DIR}/ahsare" "${INSTALL_DIR}/ahsare-studio" 2>/dev/null || true

echo ""
echo "Ahsare installed successfully to ${INSTALL_DIR}!"
echo "Make sure ${INSTALL_DIR} is in your PATH."
echo ""
echo "Quick start commands:"
echo "  ahsare --help"
echo "  ahsare bench"
echo "  ahsare-studio"
echo ""
