#!/usr/bin/env bash
# Post-evaluate lifecycle script: merge the winning approach branch to integration.
# Reads the judge verdict and performs the merge.
#
# NOTE: This script performs `git checkout` which changes the working tree.
# It is designed to run inside a disposable worktree, NOT the user's primary checkout.

set -euo pipefail

VERDICT_FILE="judge-verdict.txt"

if [ ! -f "$VERDICT_FILE" ]; then
  echo "ERROR: $VERDICT_FILE not found" >&2
  exit 1
fi

# Extract winning approach
APPROACH=$(grep -i '^PICK ' "$VERDICT_FILE" | head -1 | awk '{print tolower($2)}')
if [ -z "$APPROACH" ]; then
  echo "ERROR: No PICK verdict found in $VERDICT_FILE" >&2
  exit 1
fi

# Find the branch for the winning approach
# Branch naming convention: <plan-name>/<approach-name>
PLAN_NAME="${HENCE_PLAN_NAME:-race}"
WINNER_BRANCH="${PLAN_NAME}/${APPROACH}"

echo "Merging winner: $WINNER_BRANCH"

# Merge to integration branch
INTEGRATION_BRANCH="${HENCE_INTEGRATION_BRANCH:-integration}"
git checkout "$INTEGRATION_BRANCH"
git merge "$WINNER_BRANCH" -m "Merge winning approach: ${APPROACH} (judge selection)"

echo "Successfully merged $WINNER_BRANCH to $INTEGRATION_BRANCH"
