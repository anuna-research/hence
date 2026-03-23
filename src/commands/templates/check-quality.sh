#!/usr/bin/env bash
# Quality gate for refinement loop.
# Exit 0 = quality criteria met (loop stops).
# Exit 1 = quality issues found (loop continues).
# Write feedback to quality-feedback.txt for the next iteration's context.

set -euo pipefail

FEEDBACK_FILE="quality-feedback.txt"
ISSUES=0

# Clear stale feedback from prior iterations
rm -f "$FEEDBACK_FILE"

# --- Customize quality checks below ---

# Example: no TODO markers remaining
if grep -rn 'TODO\|FIXME\|HACK\|XXX' . --include='*.py' --include='*.rs' --include='*.ts' 2>/dev/null; then
  echo "ISSUE: TODO/FIXME markers found" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# Example: tests pass
if ! make test 2>/dev/null; then
  echo "ISSUE: Tests failed" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# Example: linter passes
if ! make lint 2>/dev/null; then
  echo "ISSUE: Linter failed" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# --- End customizable checks ---

if [ "$ISSUES" -gt 0 ]; then
  echo "Quality check failed: $ISSUES issue(s) found. See quality-feedback.txt"
  exit 1
else
  echo "Quality check passed"
  rm -f "$FEEDBACK_FILE"
  exit 0
fi
