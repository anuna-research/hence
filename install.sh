#!/usr/bin/env bash
# hence install script
# Usage: curl -fsSL https://files.anuna.io/hence/latest/install.sh | bash
set -euo pipefail

BASE_URL="https://files.anuna.io/hence/latest"
INSTALL_DIR="${HENCE_INSTALL_DIR:-$HOME/.local/bin}"

# Detect platform
OS="$(uname -s)"
ARCH="$(uname -m)"

case "${OS}-${ARCH}" in
    Linux-x86_64)   ARTIFACT="hence-linux-x86_64" ;;
    Darwin-arm64)   ARTIFACT="hence-macos-arm64" ;;
    Darwin-x86_64)  ARTIFACT="hence-macos-x86_64" ;;
    *)
        echo "Unsupported platform: ${OS}-${ARCH}" >&2
        echo "Supported: Linux x86_64, macOS arm64, macOS x86_64" >&2
        echo "For Windows, download from: ${BASE_URL}/hence-windows-x86_64.zip" >&2
        exit 1
        ;;
esac

echo "Installing hence for ${OS} ${ARCH}..."

# Download and extract
URL="${BASE_URL}/${ARTIFACT}.tar.gz"
TMPDIR=$(mktemp -d)
trap 'rm -rf "$TMPDIR"' EXIT

curl -fsSL "${URL}" -o "${TMPDIR}/hence.tar.gz"
tar xzf "${TMPDIR}/hence.tar.gz" -C "${TMPDIR}"

# Install
mkdir -p "${INSTALL_DIR}"
mv "${TMPDIR}/hence" "${INSTALL_DIR}/hence"
chmod +x "${INSTALL_DIR}/hence"

echo "Installed hence to ${INSTALL_DIR}/hence"

# Check if in PATH
if ! echo "${PATH}" | tr ':' '\n' | grep -q "^${INSTALL_DIR}$"; then
    echo ""
    echo "Add to your PATH:"
    echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
fi

echo ""
echo "Run 'hence --help' to get started."
