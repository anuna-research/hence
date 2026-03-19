#!/usr/bin/env bash
# Evaluate-check: validate that the judge produced a valid PICK verdict.
# Exit 0 = valid verdict, exit 1 = invalid or missing.

set -euo pipefail

VERDICT_FILE="judge-verdict.txt"

if [ ! -f "$VERDICT_FILE" ]; then
  echo "ERROR: $VERDICT_FILE not found. Judge must write its selection to this file." >&2
  exit 1
fi

# Extract PICK line
PICK_LINE=$(grep -i '^PICK ' "$VERDICT_FILE" | head -1)
if [ -z "$PICK_LINE" ]; then
  echo "ERROR: No 'PICK approach-{a,b,c}' line found in $VERDICT_FILE" >&2
  exit 1
fi

# Validate approach name
APPROACH=$(echo "$PICK_LINE" | awk '{print tolower($2)}')
case "$APPROACH" in
  approach-a|approach-b|approach-c)
    echo "Valid verdict: PICK $APPROACH"
    exit 0
    ;;
  *)
    echo "ERROR: Invalid approach '$APPROACH'. Must be approach-a, approach-b, or approach-c." >&2
    exit 1
    ;;
esac
