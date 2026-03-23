#!/usr/bin/env bash
# Post-evaluate lifecycle script: append experiment result to results.tsv.
# Called after evaluation completes, regardless of keep/discard decision.

set -euo pipefail

METRIC_NAME="${HENCE_EXPERIMENT_METRIC:?HENCE_EXPERIMENT_METRIC not set}"
RESULTS_FILE="results.tsv"

# Initialise results file if it doesn't exist
if [ ! -f "$RESULTS_FILE" ]; then
  printf '%s\t%s\t%s\t%s\n' "commit" "metric" "status" "description" > "$RESULTS_FILE"
fi

# Parse metric (may be absent if crash)
METRIC=$(grep -F "${METRIC_NAME}:" run.log 2>/dev/null | head -1 | awk '{print $2}' || echo "0.000000")

# Get commit hash
COMMIT=$(git rev-parse --short HEAD 2>/dev/null || echo "unknown")

# Determine status from eval result
if [ "${HENCE_EVAL_STATUS:-}" = "completed" ]; then
  STATUS="keep"
elif [ "${HENCE_EVAL_EXIT_CODE:-1}" != "0" ]; then
  STATUS="crash"
else
  STATUS="discard"
fi

# Get description from commit message
DESCRIPTION=$(git log -1 --format=%s 2>/dev/null || echo "no description")

printf '%s\t%s\t%s\t%s\n' "${COMMIT}" "${METRIC}" "${STATUS}" "${DESCRIPTION}" >> "$RESULTS_FILE"
