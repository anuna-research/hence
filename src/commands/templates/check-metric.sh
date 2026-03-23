#!/usr/bin/env bash
# Check whether the experiment metric improved over the current best.
# Called as an evaluate-check by hence after agent execution.
# Exit 0 = improved (keep), exit 1 = not improved (discard).

set -euo pipefail

METRIC_NAME="${HENCE_EXPERIMENT_METRIC:?HENCE_EXPERIMENT_METRIC not set}"
DIRECTION="${HENCE_METRIC_DIRECTION:?HENCE_METRIC_DIRECTION not set}"
BEST_FILE="best-metric.txt"

# Parse metric from run.log (use -F for fixed-string matching to avoid regex issues)
CURRENT=$(grep -F "${METRIC_NAME}:" run.log | head -1 | awk '{print $2}')
if [ -z "$CURRENT" ]; then
  echo "ERROR: metric '${METRIC_NAME}' not found in run.log" >&2
  exit 1
fi

# If no best exists yet (baseline run), accept and record
if [ ! -f "$BEST_FILE" ]; then
  echo "$CURRENT" > "$BEST_FILE"
  exit 0
fi

BEST=$(cat "$BEST_FILE")

# Compare based on direction (use -v to pass variables safely, avoiding shell injection)
if [ "$DIRECTION" = "minimize" ] || [ "$DIRECTION" = "lower" ]; then
  IMPROVED=$(awk -v cur="$CURRENT" -v best="$BEST" 'BEGIN { print (cur < best) ? 1 : 0 }')
elif [ "$DIRECTION" = "maximize" ] || [ "$DIRECTION" = "higher" ]; then
  IMPROVED=$(awk -v cur="$CURRENT" -v best="$BEST" 'BEGIN { print (cur > best) ? 1 : 0 }')
else
  echo "ERROR: unknown metric-direction '${DIRECTION}'" >&2
  exit 1
fi

if [ "$IMPROVED" = "1" ]; then
  echo "$CURRENT" > "$BEST_FILE"
  echo "IMPROVED: $METRIC_NAME $BEST -> $CURRENT"
  exit 0
else
  echo "NOT IMPROVED: $METRIC_NAME $CURRENT (best: $BEST)"
  exit 1
fi
