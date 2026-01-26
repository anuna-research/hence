#!/usr/bin/env bash
# Remote Equivalence Tests
# Verify reasoning on local plans matches hosted plans on hence.run
#
# Usage: ./tests/remote-equivalence.sh [hence.run URL]
#
# If no URL provided, creates a new hosted plan for testing.

set -euo pipefail

HENCE="${HENCE:-hence}"
TEST_DIR="$(dirname "$0")"
PLAN_FILE="${TEST_DIR}/../examples/api-project.dfl"

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
NC='\033[0m'

pass() { echo -e "${GREEN}✓${NC} $1"; }
fail() { echo -e "${RED}✗${NC} $1"; exit 1; }
info() { echo -e "${YELLOW}→${NC} $1"; }

# Normalize JSON output for comparison:
# - Convert underscores to hyphens
# - Convert assignTo to assign
# - Sort JSON arrays for stable comparison
normalize_json() {
    echo "$1" | sed 's/assignTo_/assign-/g' | sed 's/_/-/g' | jq -S 'walk(if type == "array" then sort else . end)' 2>/dev/null || echo "$1"
}

# Get or create remote plan
if [[ -n "${1:-}" ]]; then
    REMOTE_URL="$1"
    info "Using existing plan: $REMOTE_URL"
else
    info "Creating hosted plan from $PLAN_FILE..."
    REMOTE_URL=$($HENCE new "$PLAN_FILE" 2>&1 | grep -o 'https://hence.run/p/[^ ]*' | head -1)
    if [[ -z "$REMOTE_URL" ]]; then
        fail "Failed to create hosted plan"
    fi
    info "Created: $REMOTE_URL"
fi

# Download the remote plan as SPL for comparison
# This ensures we compare SPL to SPL (same naming conventions)
LOCAL_SPL=$(mktemp).spl
$HENCE cp "$REMOTE_URL" "$LOCAL_SPL" >/dev/null 2>&1
info "Downloaded SPL to: $LOCAL_SPL"

echo ""
echo "═══════════════════════════════════════════════════════════════"
echo "Equivalence Tests: Local vs Remote"
echo "═══════════════════════════════════════════════════════════════"
echo ""

# Test 1: hence next
info "Test 1: hence next"
LOCAL_NEXT=$($HENCE next "$LOCAL_SPL" --json 2>/dev/null || echo "ERROR")
REMOTE_NEXT=$($HENCE next "$REMOTE_URL" --json 2>/dev/null || echo "ERROR")

if [[ "$LOCAL_NEXT" == "$REMOTE_NEXT" ]]; then
    pass "hence next: outputs match"
else
    echo "  Local:  $LOCAL_NEXT"
    echo "  Remote: $REMOTE_NEXT"
    fail "hence next: outputs differ"
fi

# Test 2: hence status
info "Test 2: hence status"
LOCAL_STATUS=$($HENCE status "$LOCAL_SPL" --json 2>/dev/null || echo "ERROR")
REMOTE_STATUS=$($HENCE status "$REMOTE_URL" --json 2>/dev/null || echo "ERROR")

if [[ "$LOCAL_STATUS" == "$REMOTE_STATUS" ]]; then
    pass "hence status: outputs match"
else
    echo "  Local:  $LOCAL_STATUS"
    echo "  Remote: $REMOTE_STATUS"
    fail "hence status: outputs differ"
fi

# Test 3: hence assign
info "Test 3: hence assign"
LOCAL_ASSIGN=$($HENCE assign "$LOCAL_SPL" --json 2>/dev/null || echo "ERROR")
REMOTE_ASSIGN=$($HENCE assign "$REMOTE_URL" --json 2>/dev/null || echo "ERROR")

if [[ "$LOCAL_ASSIGN" == "$REMOTE_ASSIGN" ]]; then
    pass "hence assign: outputs match"
else
    echo "  Local:  $LOCAL_ASSIGN"
    echo "  Remote: $REMOTE_ASSIGN"
    fail "hence assign: outputs differ"
fi

# Test 4: hence board (text output, normalize whitespace)
info "Test 4: hence board"
LOCAL_BOARD=$($HENCE board "$LOCAL_SPL" 2>/dev/null | tr -s ' ' || echo "ERROR")
REMOTE_BOARD=$($HENCE board "$REMOTE_URL" 2>/dev/null | tr -s ' ' || echo "ERROR")

if [[ "$LOCAL_BOARD" == "$REMOTE_BOARD" ]]; then
    pass "hence board: outputs match"
else
    fail "hence board: outputs differ"
fi

# Test 5: hence explain (pick first ready task)
info "Test 5: hence explain"
FIRST_READY=$($HENCE next "$LOCAL_SPL" --json 2>/dev/null | jq -r '.next_actions[0] // empty' 2>/dev/null || echo "")
if [[ -n "$FIRST_READY" ]]; then
    LOCAL_EXPLAIN=$($HENCE explain "$LOCAL_SPL" "$FIRST_READY" 2>/dev/null || echo "ERROR")
    REMOTE_EXPLAIN=$($HENCE explain "$REMOTE_URL" "$FIRST_READY" 2>/dev/null || echo "ERROR")

    if [[ "$LOCAL_EXPLAIN" == "$REMOTE_EXPLAIN" ]]; then
        pass "hence explain $FIRST_READY: outputs match"
    else
        fail "hence explain $FIRST_READY: outputs differ"
    fi
else
    info "Skipping explain test (no ready tasks)"
fi

# Test 6: Mutation equivalence (complete a task, check next)
info "Test 6: Mutation equivalence"

# Create fresh remote plan and download as SPL
TEMP_REMOTE=$($HENCE new "$PLAN_FILE" 2>&1 | grep -o 'https://hence.run/p/[^ ]*' | head -1)
TEMP_LOCAL=$(mktemp).spl
$HENCE cp "$TEMP_REMOTE" "$TEMP_LOCAL" >/dev/null 2>&1

# Get a task to complete
TASK_TO_COMPLETE=$($HENCE next "$TEMP_LOCAL" --json 2>/dev/null | jq -r '.next_actions[0] // empty' 2>/dev/null || echo "")

if [[ -n "$TASK_TO_COMPLETE" ]]; then
    # Extract task name (remove assign- prefix if present)
    TASK_NAME=$(echo "$TASK_TO_COMPLETE" | sed 's/^assign-//' | sed 's/-[^-]*$//')

    $HENCE complete "$TEMP_LOCAL" "$TASK_NAME" >/dev/null 2>&1 || true
    $HENCE complete "$TEMP_REMOTE" "$TASK_NAME" >/dev/null 2>&1 || true

    LOCAL_AFTER=$($HENCE next "$TEMP_LOCAL" --json 2>/dev/null || echo "ERROR")
    REMOTE_AFTER=$($HENCE next "$TEMP_REMOTE" --json 2>/dev/null || echo "ERROR")

    if [[ "$LOCAL_AFTER" == "$REMOTE_AFTER" ]]; then
        pass "Mutation: next after complete matches"
    else
        echo "  Local:  $LOCAL_AFTER"
        echo "  Remote: $REMOTE_AFTER"
        fail "Mutation: next after complete differs"
    fi

    # Cleanup temp remote
    $HENCE rm "$TEMP_REMOTE" >/dev/null 2>&1 || true
else
    info "Skipping mutation test (no tasks to complete)"
fi

# Cleanup
rm -f "$TEMP_LOCAL" "$LOCAL_SPL"

echo ""
echo "═══════════════════════════════════════════════════════════════"
echo -e "${GREEN}All equivalence tests passed${NC}"
echo "═══════════════════════════════════════════════════════════════"
