#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

set -e

# Hence Release Script
# Usage: ./release.sh [version]
# Example: ./release.sh 0.2.0

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

info() { echo -e "${GREEN}[INFO]${NC} $1"; }
warn() { echo -e "${YELLOW}[WARN]${NC} $1"; }
error() { echo -e "${RED}[ERROR]${NC} $1"; exit 1; }

# Get version from argument or prompt
VERSION="${1:-}"

if [[ -z "$VERSION" ]]; then
  # Get current version from info.rkt
  CURRENT=$(grep 'define version' info.rkt | grep -o '"[^"]*"' | tr -d '"')
  echo "Current version: $CURRENT"
  read -p "Enter new version (without 'v' prefix): " VERSION
fi

if [[ -z "$VERSION" ]]; then
  error "Version is required"
fi

# Validate version format
if ! [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  error "Invalid version format. Use semver: X.Y.Z"
fi

TAG="v$VERSION"

info "Preparing release $TAG"

# Check for uncommitted changes
if ! git diff --quiet || ! git diff --cached --quiet; then
  error "You have uncommitted changes. Commit or stash them first."
fi

# Check if tag already exists
if git rev-parse "$TAG" >/dev/null 2>&1; then
  error "Tag $TAG already exists"
fi

# Update version in info.rkt and main.rkt
info "Updating version in info.rkt and main.rkt..."
sed -i '' "s/(define version \"[^\"]*\")/(define version \"$VERSION\")/" info.rkt
sed -i '' "s/(define hence-version \"[^\"]*\")/(define hence-version \"$VERSION\")/" main.rkt

# Run tests
info "Running tests..."
make test

# Commit version bump
info "Committing version bump..."
git add info.rkt main.rkt
git commit -m "chore: bump version to $VERSION"

# Create and push tag
info "Creating tag $TAG..."
git tag -a "$TAG" -m "Release $VERSION"

# Push to remote
info "Pushing to origin..."
git push origin main
git push origin "$TAG"

echo ""
info "Release $TAG published!"
echo ""
echo "Woodpecker release pipeline triggered."
echo "Release will be available at:"
echo "  https://files.anuna.io/hence/$TAG/"
echo "  https://files.anuna.io/hence/latest/"
