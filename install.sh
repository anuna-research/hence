#!/usr/bin/env bash
# hence install script
# Usage: curl -fsSL https://hence.run/install.sh | bash
set -euo pipefail

REPO="anuna/hence"
API_BASE="https://codeberg.org/api/v1"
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
        exit 1
        ;;
esac

# Get latest release tag
echo "Fetching latest release..."
LATEST=$(curl -fsSL "${API_BASE}/repos/${REPO}/releases/latest" \
    | grep '"tag_name"' | head -1 | sed 's/.*"tag_name": *"\(.*\)".*/\1/')

if [ -z "${LATEST}" ]; then
    echo "Error: Could not determine latest release" >&2
    exit 1
fi

echo "Installing hence ${LATEST} for ${OS} ${ARCH}..."

# Download and extract
URL="https://codeberg.org/${REPO}/releases/download/${LATEST}/${ARTIFACT}.tar.gz"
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
