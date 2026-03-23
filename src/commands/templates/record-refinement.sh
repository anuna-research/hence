#!/usr/bin/env bash
# Post-evaluate lifecycle script for refinement loop.
# Records iteration result. On quality pass, asserts (given quality-passed)
# to trigger the defeater rule that stops the loop.

set -euo pipefail

LOG_FILE="refinement-log.tsv"
PLAN_FILE="${HENCE_PLAN:?HENCE_PLAN not set}"

# Initialise log if it doesn't exist
if [ ! -f "$LOG_FILE" ]; then
  printf '%s\t%s\t%s\n' "version" "status" "feedback_summary" > "$LOG_FILE"
fi

VERSION="${HENCE_TASK_VERSION:-unknown}"
STATUS="${HENCE_EVAL_STATUS:-unknown}"

# Summarize feedback (first line, truncated)
FEEDBACK=""
if [ -f "quality-feedback.txt" ]; then
  FEEDBACK=$(head -1 quality-feedback.txt 2>/dev/null || echo "")
fi

printf '%s\t%s\t%s\n' "${VERSION}" "${STATUS}" "${FEEDBACK}" >> "$LOG_FILE"

# If quality passed, assert the termination fact
if [ "$STATUS" = "completed" ]; then
  hence task assert '(given quality-passed)' "$PLAN_FILE"
  echo "Quality achieved at iteration ${VERSION}. Loop will terminate."
fi
