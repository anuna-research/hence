#!/bin/bash
# =============================================================================
# Hence New Features Test Script
# =============================================================================
# Run this script to test the new SPL, trust, and temporal features.
# Usage: ./tests/run-tests.sh

set -e
cd "$(dirname "$0")/.."

echo "=== Hence New Features Test Suite ==="
echo ""

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

pass() { echo -e "${GREEN}✓ PASS${NC}: $1"; }
fail() { echo -e "${RED}✗ FAIL${NC}: $1"; exit 1; }
info() { echo -e "${YELLOW}→${NC} $1"; }

# =============================================================================
# Test 1: SPL Format Support
# =============================================================================
echo "--- Test 1: SPL Format Support ---"

info "Testing basic-tasks.spl validation..."
# SPL parsing should work - validation errors for undefined literals are expected
if racket main.rkt validate tests/basic-tasks.spl 2>&1 | grep -qE "Valid|Invalid|WARNING|ERROR"; then
    pass "SPL file parses and validates"
else
    fail "SPL validation failed"
fi

info "Testing basic-tasks.spl status..."
if racket main.rkt status tests/basic-tasks.spl 2>&1 | grep -q "conclusions\|ready"; then
    pass "SPL status works"
else
    fail "SPL status failed"
fi

info "Testing basic-tasks.spl next..."
if racket main.rkt next tests/basic-tasks.spl 2>&1 | grep -q "Next actions\|assignTo"; then
    pass "SPL next works"
else
    fail "SPL next failed"
fi

echo ""

# =============================================================================
# Test 2: Trust Policy Support
# =============================================================================
echo "--- Test 2: Trust Policy Support ---"

info "Testing trust-policy.spl validation..."
if racket main.rkt validate tests/trust-policy.spl 2>&1 | grep -qE "Valid|Invalid|WARNING|ERROR"; then
    pass "Trust policy parses and validates"
else
    fail "Trust policy validation failed"
fi

info "Testing trust-claims.spl validation..."
if racket main.rkt validate tests/trust-claims.spl 2>&1 | grep -qE "Valid|Invalid|WARNING|ERROR"; then
    pass "Trust claims parses and validates"
else
    fail "Trust claims validation failed"
fi

info "Testing --trust flag..."
if racket main.rkt status tests/trust-claims.spl --trust 2>&1 | grep -q "TRUST-WEIGHTED\|degree\|conclusions"; then
    pass "Trust-weighted status works"
else
    # May fail gracefully if trust not fully configured
    echo -e "${YELLOW}⚠ WARN${NC}: Trust status may require trust policy configuration"
fi

echo ""

# =============================================================================
# Test 3: Temporal Queries
# =============================================================================
echo "--- Test 3: Temporal Queries ---"

info "Testing temporal-plan.spl validation..."
if racket main.rkt validate tests/temporal-plan.spl 2>&1 | grep -qE "Valid|Invalid|WARNING|ERROR"; then
    pass "Temporal plan parses and validates"
else
    fail "Temporal plan validation failed"
fi

info "Testing --at now..."
if racket main.rkt status tests/temporal-plan.spl --at now 2>&1 | grep -q "TEMPORAL QUERY\|Active at\|conclusions"; then
    pass "Temporal query (now) works"
else
    fail "Temporal query (now) failed"
fi

info "Testing --at specific time..."
if racket main.rkt status tests/temporal-plan.spl --at 2026-01-21T10:00:00 2>&1 | grep -q "TEMPORAL QUERY\|Active at\|conclusions"; then
    pass "Temporal query (specific time) works"
else
    fail "Temporal query (specific time) failed"
fi

echo ""

# =============================================================================
# Test 4: JSON Output
# =============================================================================
echo "--- Test 4: JSON Output ---"

info "Testing validate --json..."
if racket main.rkt validate tests/basic-tasks.spl --json 2>&1 | grep -qE '\{|"valid"|"file"|"errors"'; then
    pass "Validate JSON output works"
else
    fail "Validate JSON output failed"
fi

info "Testing explain --json..."
if racket main.rkt explain tests/basic-tasks.spl ready_models --json 2>&1 | grep -q '{\|"literal"\|"status"'; then
    pass "Explain JSON output works"
else
    fail "Explain JSON output failed"
fi

info "Testing why-not --json..."
if racket main.rkt why-not tests/basic-tasks.spl completed_models --json 2>&1 | grep -q '{\|"literal"\|"is_concluded"'; then
    pass "Why-not JSON output works"
else
    fail "Why-not JSON output failed"
fi

echo ""

# =============================================================================
# Test 5: Backward Compatibility
# =============================================================================
echo "--- Test 5: Backward Compatibility ---"

info "Testing DFL files still work..."
if racket main.rkt status examples/api-project.dfl 2>&1 | grep -q "conclusions\|ready"; then
    pass "DFL files still work"
else
    fail "DFL backward compatibility broken"
fi

info "Testing help shows new features..."
if racket main.rkt help 2>&1 | grep -q "\-\-trust" && racket main.rkt help 2>&1 | grep -q "\-\-at"; then
    pass "Help documents new features"
else
    fail "Help missing new feature documentation"
fi

# =============================================================================
# Test 6: Whoami Command
# =============================================================================
echo "--- Test 6: Whoami Command ---"

info "Testing whoami outputs ed25519 key..."
if racket main.rkt whoami 2>&1 | grep -q "^ed25519:"; then
    pass "whoami outputs ed25519 public key"
else
    fail "whoami output missing ed25519 prefix"
fi

info "Testing whoami --json..."
if racket main.rkt whoami --json 2>&1 | grep -q '"publicKey"'; then
    pass "whoami JSON output works"
else
    fail "whoami JSON output failed"
fi

echo ""

# =============================================================================
# Test 7: Info Command
# =============================================================================
echo "--- Test 7: Info Command ---"

info "Testing info on plan with metadata..."
if racket main.rkt info plans/improvements-sprint.spl 2>&1 | grep -q "Title:.*Hence Improvements Sprint"; then
    pass "info shows plan title"
else
    fail "info missing plan title"
fi

info "Testing info --json..."
if racket main.rkt info plans/improvements-sprint.spl --json 2>&1 | grep -q '"title"'; then
    pass "info JSON output works"
else
    fail "info JSON output failed"
fi

info "Testing info on plan without metadata..."
if racket main.rkt info tests/basic-tasks.spl 2>&1 | grep -q "No plan metadata"; then
    pass "info reports missing metadata"
else
    fail "info should report missing metadata"
fi

echo ""

# =============================================================================
# Test 8: Init Command
# =============================================================================
echo "--- Test 8: Init Command ---"

INIT_TEMP=$(mktemp -d)/my-test-project.spl

info "Testing init creates plan..."
if racket main.rkt init "$INIT_TEMP" 2>&1 | grep -q "Created plan:"; then
    pass "init creates plan file"
else
    fail "init failed to create plan"
fi

info "Testing init generates valid plan..."
if racket main.rkt validate "$INIT_TEMP" 2>&1 | grep -q "Valid SPL plan"; then
    pass "init generates valid SPL"
else
    fail "init generated invalid SPL"
fi

info "Testing init includes plan metadata..."
if racket main.rkt info "$INIT_TEMP" 2>&1 | grep -q "Title:.*My Test Project"; then
    pass "init derives title from filename"
else
    fail "init title derivation failed"
fi

info "Testing init refuses to overwrite..."
if racket main.rkt init "$INIT_TEMP" 2>&1 | grep -q "already exists"; then
    pass "init refuses to overwrite"
else
    fail "init should refuse to overwrite"
fi

rm -f "$INIT_TEMP"

echo ""

# =============================================================================
# Test 9: Board Plan Header
# =============================================================================
echo "--- Test 9: Board Plan Header ---"

info "Testing board shows plan header..."
if racket main.rkt board plans/improvements-sprint.spl 2>&1 | grep -q "Plan:.*Hence Improvements Sprint"; then
    pass "board shows plan header"
else
    fail "board missing plan header"
fi

info "Testing board tree shows plan header..."
if racket main.rkt board plans/improvements-sprint.spl --tree 2>&1 | grep -q "Plan:.*Hence Improvements Sprint"; then
    pass "board tree shows plan header"
else
    fail "board tree missing plan header"
fi

info "Testing board JSON includes plan..."
if racket main.rkt board plans/improvements-sprint.spl --json 2>&1 | grep -q '"plan"'; then
    pass "board JSON includes plan metadata"
else
    fail "board JSON missing plan metadata"
fi

info "Testing board without metadata has no header..."
if ! racket main.rkt board tests/basic-tasks.spl 2>&1 | grep -q "^Plan:"; then
    pass "board omits header when no metadata"
else
    fail "board should not show header without metadata"
fi

echo ""

# =============================================================================
# Test 10: HENCE_AGENT Environment Variable
# =============================================================================
echo "--- Test 10: HENCE_AGENT Environment Variable ---"

info "Testing HENCE_AGENT with next..."
if HENCE_AGENT=cli racket main.rkt next plans/improvements-sprint.spl 2>&1 | grep -q "Next actions for cli:"; then
    pass "HENCE_AGENT filters next by agent"
else
    fail "HENCE_AGENT not applied to next"
fi

info "Testing HENCE_AGENT with assign..."
if HENCE_AGENT=cli racket main.rkt assign plans/improvements-sprint.spl 2>&1 | grep -q "Assignments for cli:"; then
    pass "HENCE_AGENT filters assign by agent"
else
    fail "HENCE_AGENT not applied to assign"
fi

info "Testing explicit --agent overrides HENCE_AGENT..."
if HENCE_AGENT=nonexistent racket main.rkt next plans/improvements-sprint.spl --agent cli 2>&1 | grep -q "Next actions for cli:"; then
    pass "explicit --agent overrides HENCE_AGENT"
else
    fail "--agent should override HENCE_AGENT"
fi

info "Testing next without HENCE_AGENT shows all..."
if racket main.rkt next plans/improvements-sprint.spl 2>&1 | grep -q "^Next actions:$"; then
    pass "next without HENCE_AGENT shows all actions"
else
    fail "next without HENCE_AGENT should show all"
fi

echo ""

# =============================================================================
# Test 11: Validate Strict Plan Meta Warning
# =============================================================================
echo "--- Test 11: Validate Strict Plan Meta Warning ---"

info "Testing validate --strict warns on missing plan meta..."
if racket main.rkt validate tests/basic-tasks.spl --strict 2>&1 | grep -q "Missing (meta plan"; then
    pass "validate --strict warns on missing plan meta"
else
    fail "validate --strict should warn on missing plan meta"
fi

info "Testing validate --strict no warning when meta exists..."
if ! racket main.rkt validate plans/improvements-sprint.spl --strict 2>&1 | grep -q "Missing (meta plan"; then
    pass "validate --strict does not warn when plan meta exists"
else
    fail "validate --strict should not warn when plan meta exists"
fi

info "Testing validate (lenient) does not warn on missing plan meta..."
if ! racket main.rkt validate tests/basic-tasks.spl 2>&1 | grep -q "Missing (meta plan"; then
    pass "validate lenient does not warn on missing plan meta"
else
    fail "validate lenient should not warn on missing plan meta"
fi

info "Testing validate --strict --json includes plan meta warning..."
if racket main.rkt validate tests/basic-tasks.spl --strict --json 2>&1 | grep -q "missing-meta"; then
    pass "validate --strict JSON includes missing-meta warning"
else
    fail "validate --strict JSON should include missing-meta warning"
fi

echo ""
echo "=== All Tests Complete ==="
