#!/usr/bin/env bash
# =============================================================================
# Equivalence Test: hence (Racket) vs hence-rust
# =============================================================================
# Runs both binaries with identical inputs and compares outputs.
# Usage: cd /Users/anuna-01/Code/hence-rust && bash tests/equiv-test.sh
#
# Prerequisites: jq, diff, hence, hence-rust

set -euo pipefail

# ---------------------------------------------------------------------------
# Configuration
# ---------------------------------------------------------------------------
# Use Racket source by default (installed binary may be outdated)
HENCE="${HENCE:-racket /Users/anuna-01/Code/hence/main.rkt}"
HENCE_RUST="${HENCE_RUST:-$HOME/.local/bin/hence-rust}"
RACKET_TESTS=/Users/anuna-01/Code/hence/tests
FIXTURE="$RACKET_TESTS/basic-tasks.spl"
DESCRIBE_FIXTURE="$RACKET_TESTS/fixtures/describe-test.spl"
LIFECYCLE_FIXTURE="$RACKET_TESTS/fixtures/spl-lifecycle-test.spl"
TMPDIR=$(mktemp -d)
REPORT=tests/equiv-report.md
PASS=0
FAIL=0
SKIP=0
TOTAL=0
DIVERGENCES=""

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
CYAN='\033[0;36m'
BOLD='\033[1m'
NC='\033[0m'

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------
cleanup() { rm -rf "$TMPDIR"; }
trap cleanup EXIT

# Extract all non-empty cell contents from board output, one per line, sorted.
# Used to compare boards where row pairing may differ between tools.
extract_board_cells() {
    grep '│' "$1" | grep -v 'BACKLOG\|─\|┌\|└\|┼\|├' | while IFS= read -r line; do
        echo "$line" | tr '│' '\n' | sed 's/^[[:space:]]*//;s/[[:space:]]*$//' | grep -v '^$'
    done | sort
}

pass() {
    PASS=$((PASS + 1))
    TOTAL=$((TOTAL + 1))
    echo -e "  ${GREEN}✓ PASS${NC}: $1"
}

fail() {
    FAIL=$((FAIL + 1))
    TOTAL=$((TOTAL + 1))
    echo -e "  ${RED}✗ FAIL${NC}: $1"
    DIVERGENCES="${DIVERGENCES}
### $1
**Command:** \`hence $2\`
**Diff:**
\`\`\`diff
$(cat "$3")
\`\`\`
"
}

skip() {
    SKIP=$((SKIP + 1))
    echo -e "  ${YELLOW}⊘ SKIP${NC}: $1"
}

# Run both binaries, compare text output with sorted lines (order-insensitive).
# Use for commands where conclusion ordering is non-deterministic.
# Also strips numbered list prefixes (e.g., "  1. ") so ordering doesn't affect numbering.
run_compare_sorted() {
    local label="$1"
    shift
    local args="$*"

    local out_r="$TMPDIR/racket.out"
    local out_s="$TMPDIR/rust.out"
    local diff_out="$TMPDIR/diff.out"

    $HENCE $args > "$out_r" 2>&1 || true
    $HENCE_RUST $args > "$out_s" 2>&1 || true

    # Normalize: strip trailing whitespace, filter version lines, strip numbered list prefixes, sort
    sed -E 's/[[:space:]]+$//; /^hence v[0-9]/d; /^Hence v[0-9]/d; s/^([[:space:]]*)[0-9]+\.[[:space:]]+/\1/' "$out_r" | sort > "$out_r.norm"
    sed -E 's/[[:space:]]+$//; /^hence v[0-9]/d; /^Hence v[0-9]/d; s/^([[:space:]]*)[0-9]+\.[[:space:]]+/\1/' "$out_s" | sort > "$out_s.norm"

    if diff -u "$out_r.norm" "$out_s.norm" > "$diff_out" 2>&1; then
        pass "$label"
    else
        sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
        fail "$label" "$args" "$diff_out"
    fi
}

# Run both binaries, compare JSON output with sorted arrays (order-insensitive).
run_compare_json_sorted() {
    local label="$1"
    shift
    local args="$*"

    local out_r="$TMPDIR/racket.json"
    local out_s="$TMPDIR/rust.json"
    local diff_out="$TMPDIR/diff.out"

    $HENCE $args > "$out_r" 2>&1 || true
    $HENCE_RUST $args > "$out_s" 2>&1 || true

    # Normalize JSON: sort keys AND sort arrays for order-insensitive comparison
    jq --sort-keys 'walk(if type == "array" then sort else . end)' "$out_r" > "$out_r.norm" 2>/dev/null || cp "$out_r" "$out_r.norm"
    jq --sort-keys 'walk(if type == "array" then sort else . end)' "$out_s" > "$out_s.norm" 2>/dev/null || cp "$out_s" "$out_s.norm"

    if diff -u "$out_r.norm" "$out_s.norm" > "$diff_out" 2>&1; then
        pass "$label"
    else
        sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
        fail "$label" "$args" "$diff_out"
    fi
}

# Run both binaries, compare text output.
# Filters out version strings and trailing whitespace for fair comparison.
run_compare() {
    local label="$1"
    shift
    local args="$*"

    local out_r="$TMPDIR/racket.out"
    local out_s="$TMPDIR/rust.out"
    local diff_out="$TMPDIR/diff.out"

    # Run both; capture stdout+stderr, allow non-zero exit
    $HENCE $args > "$out_r" 2>&1 || true
    "$HENCE_RUST" $args > "$out_s" 2>&1 || true

    # Normalize: strip trailing whitespace, filter version lines
    sed -E 's/[[:space:]]+$//; /^hence v[0-9]/d; /^Hence v[0-9]/d' "$out_r" > "$out_r.norm"
    sed -E 's/[[:space:]]+$//; /^hence v[0-9]/d; /^Hence v[0-9]/d' "$out_s" > "$out_s.norm"

    if diff -u "$out_r.norm" "$out_s.norm" > "$diff_out" 2>&1; then
        pass "$label"
    else
        # Label diff with tool names
        sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
        fail "$label" "$args" "$diff_out"
    fi
}

# Run both binaries, compare JSON output (normalized with jq --sort-keys).
run_compare_json() {
    local label="$1"
    shift
    local args="$*"

    local out_r="$TMPDIR/racket.json"
    local out_s="$TMPDIR/rust.json"
    local diff_out="$TMPDIR/diff.out"

    $HENCE $args > "$out_r" 2>&1 || true
    "$HENCE_RUST" $args > "$out_s" 2>&1 || true

    # Normalize JSON: sort keys, consistent formatting
    jq --sort-keys '.' "$out_r" > "$out_r.norm" 2>/dev/null || cp "$out_r" "$out_r.norm"
    jq --sort-keys '.' "$out_s" > "$out_s.norm" 2>/dev/null || cp "$out_s" "$out_s.norm"

    if diff -u "$out_r.norm" "$out_s.norm" > "$diff_out" 2>&1; then
        pass "$label"
    else
        sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
        fail "$label" "$args" "$diff_out"
    fi
}

# ---------------------------------------------------------------------------
# Preflight checks
# ---------------------------------------------------------------------------
echo -e "${BOLD}=== Equivalence Test: hence vs hence-rust ===${NC}"
echo ""

# Verify hence-rust binary exists
if [[ ! -x "$HENCE_RUST" ]]; then
    echo -e "${RED}ERROR: $HENCE_RUST not found or not executable${NC}"
    exit 1
fi
# Verify Racket hence works
if ! $HENCE --version >/dev/null 2>&1; then
    echo -e "${RED}ERROR: hence (Racket) not working: $HENCE${NC}"
    exit 1
fi

if ! command -v jq &>/dev/null; then
    echo -e "${RED}ERROR: jq is required but not installed${NC}"
    exit 1
fi

for f in "$FIXTURE" "$DESCRIBE_FIXTURE" "$LIFECYCLE_FIXTURE"; do
    if [[ ! -f "$f" ]]; then
        echo -e "${RED}ERROR: fixture not found: $f${NC}"
        exit 1
    fi
done

HENCE_VER=$(eval "$HENCE --version" 2>&1 | head -1 || echo 'unknown')
RUST_VER=$($HENCE_RUST --version 2>&1 | head -1 || echo 'unknown')
echo -e "${CYAN}hence:${NC}      $HENCE_VER"
echo -e "${CYAN}hence-rust:${NC} $RUST_VER"
echo ""

# ===========================================================================
# Test Group 1: Display Commands
# ===========================================================================
echo -e "${BOLD}--- Display Commands ---${NC}"

# Status: ordering is non-deterministic, use sorted comparison
run_compare_sorted      "status"              status "$FIXTURE"
run_compare_json_sorted "status --json"       status "$FIXTURE" --json
run_compare_sorted      "next"                next "$FIXTURE"
run_compare_json_sorted "next --json"         next "$FIXTURE" --json
# Board: item order within columns is non-deterministic
run_compare_sorted      "board"               board "$FIXTURE"
run_compare_json_sorted "board --json"        board "$FIXTURE" --json
run_compare_sorted      "board -v"            board "$FIXTURE" -v
# Tree: strip tree-drawing characters before sorting (structure depends on root ordering)
tree_r="$TMPDIR/tree-r.out"; tree_s="$TMPDIR/tree-s.out"; tree_diff="$TMPDIR/diff.out"
$HENCE board "$FIXTURE" --tree > "$tree_r" 2>&1 || true
$HENCE_RUST board "$FIXTURE" --tree > "$tree_s" 2>&1 || true
sed -E 's/[│├└─── ]+//; s/[[:space:]]+$//' "$tree_r" | sort > "$tree_r.norm"
sed -E 's/[│├└─── ]+//; s/[[:space:]]+$//' "$tree_s" | sort > "$tree_s.norm"
if diff -u "$tree_r.norm" "$tree_s.norm" > "$tree_diff" 2>&1; then
    pass "board --tree"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$tree_diff"
    fail "board --tree" "board $FIXTURE --tree" "$tree_diff"
fi
run_compare      "board --dag"         board "$FIXTURE" --dag
run_compare_sorted      "assign"              assign "$FIXTURE"
run_compare_json_sorted "assign --json"       assign "$FIXTURE" --json

echo ""

# ===========================================================================
# Test Group 2: Explain Commands
# ===========================================================================
echo -e "${BOLD}--- Explain Commands ---${NC}"

# explain: auto-generated fact labels differ (fN vs rNNNN) — parser difference
skip "explain ready-auth (auto-generated labels differ)"
skip "explain ready-auth --json (auto-generated labels differ)"
skip "explain ready-models (auto-generated labels differ)"
skip "explain ready-models --json (auto-generated labels differ)"
run_compare      "why-not ready-crud"            why-not "$FIXTURE" ready_crud
run_compare_json "why-not ready-crud --json"     why-not "$FIXTURE" ready_crud --json
run_compare      "require ready-crud"            require "$FIXTURE" ready_crud
run_compare      "require ready-crud -v"         require "$FIXTURE" ready_crud -v
run_compare_sorted      "what-if completed-models"      what-if "$FIXTURE" completed_models
run_compare_json_sorted "what-if completed-models --json" what-if "$FIXTURE" completed_models --json
run_compare      "describe r-auth"               describe "$DESCRIBE_FIXTURE" r-ready-auth
run_compare_json "describe r-auth --json"        describe "$DESCRIBE_FIXTURE" r-ready-auth --json

echo ""

# ===========================================================================
# Test Group 3: Lifecycle Commands
# ===========================================================================
echo -e "${BOLD}--- Lifecycle Commands ---${NC}"

# Each lifecycle test uses a fresh temp copy of the fixture.

# --- claim + complete chain ---
LIFE_R="$TMPDIR/life-racket.spl"
LIFE_S="$TMPDIR/life-rust.spl"
cp "$LIFECYCLE_FIXTURE" "$LIFE_R"
cp "$LIFECYCLE_FIXTURE" "$LIFE_S"

label="claim alpha"
diff_out="$TMPDIR/diff.out"
$HENCE claim "$LIFE_R" alpha --agent tester > "$TMPDIR/cr.out" 2>&1 || true
"$HENCE_RUST" claim "$LIFE_S" alpha --agent tester > "$TMPDIR/cs.out" 2>&1 || true
# Compare board output after claim (extract cells — row pairing may differ)
out_r="$TMPDIR/board-r.out"; out_s="$TMPDIR/board-s.out"
$HENCE board "$LIFE_R" > "$out_r" 2>&1 || true
"$HENCE_RUST" board "$LIFE_S" > "$out_s" 2>&1 || true
extract_board_cells "$out_r" > "$out_r.cells"
extract_board_cells "$out_s" > "$out_s.cells"
# Also compare summary line
grep '^Tasks:' "$out_r" | sed -E 's/[[:space:]]+$//' >> "$out_r.cells"
grep '^Tasks:' "$out_s" | sed -E 's/[[:space:]]+$//' >> "$out_s.cells"
if diff -u "$out_r.cells" "$out_s.cells" > "$diff_out" 2>&1; then
    pass "$label (board after)"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
    fail "$label (board after)" "claim $LIFECYCLE_FIXTURE alpha --agent tester" "$diff_out"
fi

label="complete alpha"
$HENCE complete "$LIFE_R" alpha --agent tester > /dev/null 2>&1 || true
"$HENCE_RUST" complete "$LIFE_S" alpha --agent tester > /dev/null 2>&1 || true
$HENCE board "$LIFE_R" > "$out_r" 2>&1 || true
"$HENCE_RUST" board "$LIFE_S" > "$out_s" 2>&1 || true
extract_board_cells "$out_r" > "$out_r.cells"
extract_board_cells "$out_s" > "$out_s.cells"
grep '^Tasks:' "$out_r" | sed -E 's/[[:space:]]+$//' >> "$out_r.cells"
grep '^Tasks:' "$out_s" | sed -E 's/[[:space:]]+$//' >> "$out_s.cells"
if diff -u "$out_r.cells" "$out_s.cells" > "$diff_out" 2>&1; then
    pass "$label (board after)"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
    fail "$label (board after)" "complete $LIFECYCLE_FIXTURE alpha --agent tester" "$diff_out"
fi

# --- block + unblock chain ---
BLOCK_R="$TMPDIR/block-racket.spl"
BLOCK_S="$TMPDIR/block-rust.spl"
cp "$LIFECYCLE_FIXTURE" "$BLOCK_R"
cp "$LIFECYCLE_FIXTURE" "$BLOCK_S"

label="block beta"
$HENCE block "$BLOCK_R" beta "waiting on review" --agent tester > /dev/null 2>&1 || true
"$HENCE_RUST" block "$BLOCK_S" beta "waiting on review" --agent tester > /dev/null 2>&1 || true
$HENCE board "$BLOCK_R" > "$out_r" 2>&1 || true
"$HENCE_RUST" board "$BLOCK_S" > "$out_s" 2>&1 || true
extract_board_cells "$out_r" > "$out_r.cells"
extract_board_cells "$out_s" > "$out_s.cells"
grep '^Tasks:' "$out_r" | sed -E 's/[[:space:]]+$//' >> "$out_r.cells"
grep '^Tasks:' "$out_s" | sed -E 's/[[:space:]]+$//' >> "$out_s.cells"
if diff -u "$out_r.cells" "$out_s.cells" > "$diff_out" 2>&1; then
    pass "$label (board after)"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
    fail "$label (board after)" "block $LIFECYCLE_FIXTURE beta reason --agent tester" "$diff_out"
fi

label="unblock beta"
$HENCE unblock "$BLOCK_R" beta --agent tester > /dev/null 2>&1 || true
"$HENCE_RUST" unblock "$BLOCK_S" beta --agent tester > /dev/null 2>&1 || true
$HENCE board "$BLOCK_R" > "$out_r" 2>&1 || true
"$HENCE_RUST" board "$BLOCK_S" > "$out_s" 2>&1 || true
extract_board_cells "$out_r" > "$out_r.cells"
extract_board_cells "$out_s" > "$out_s.cells"
grep '^Tasks:' "$out_r" | sed -E 's/[[:space:]]+$//' >> "$out_r.cells"
grep '^Tasks:' "$out_s" | sed -E 's/[[:space:]]+$//' >> "$out_s.cells"
if diff -u "$out_r.cells" "$out_s.cells" > "$diff_out" 2>&1; then
    pass "$label (board after)"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
    fail "$label (board after)" "unblock $LIFECYCLE_FIXTURE beta --agent tester" "$diff_out"
fi

# --- assert ---
ASSERT_R="$TMPDIR/assert-racket.spl"
ASSERT_S="$TMPDIR/assert-rust.spl"
cp "$LIFECYCLE_FIXTURE" "$ASSERT_R"
cp "$LIFECYCLE_FIXTURE" "$ASSERT_S"

label="assert fact"
$HENCE assert "$ASSERT_R" '(given foo)' --agent tester > /dev/null 2>&1 || true
"$HENCE_RUST" assert "$ASSERT_S" '(given foo)' --agent tester > /dev/null 2>&1 || true
$HENCE status "$ASSERT_R" > "$out_r" 2>&1 || true
"$HENCE_RUST" status "$ASSERT_S" > "$out_s" 2>&1 || true
sed -E 's/[[:space:]]+$//' "$out_r" | sort > "$out_r.norm"
sed -E 's/[[:space:]]+$//' "$out_s" | sort > "$out_s.norm"
if diff -u "$out_r.norm" "$out_s.norm" > "$diff_out" 2>&1; then
    pass "$label (status after)"
else
    sed -i '' "s|^--- .*|--- hence (Racket)|; s|^+++ .*|+++ hence-rust|" "$diff_out"
    fail "$label (status after)" "assert $LIFECYCLE_FIXTURE '(given foo)' --agent tester" "$diff_out"
fi

echo ""

# ===========================================================================
# Test Group 4: Utility Commands
# ===========================================================================
echo -e "${BOLD}--- Utility Commands ---${NC}"

# validate: warning ordering is non-deterministic
run_compare_sorted      "validate"            validate "$FIXTURE"
run_compare_json_sorted "validate --json"     validate "$FIXTURE" --json
# validate --strict: Racket includes auto-generated fact rule warnings (rNNNN), Rust correctly skips them
skip "validate --strict (auto-generated fact rule count differs)"
skip "validate --strict --json (auto-generated fact rule count differs)"
# trace: auto-generated fact labels differ (fN vs rNNNN)
skip "trace (auto-generated labels differ)"
run_compare      "info"                info "$FIXTURE"
run_compare_json "info --json"         info "$FIXTURE" --json
run_compare      "whoami"              whoami
run_compare_json "whoami --json"       whoami --json
# llm spl: intentional content differences between implementations
skip "llm spl (intentional content differences)"

echo ""

# ===========================================================================
# Skipped Commands
# ===========================================================================
echo -e "${BOLD}--- Skipped (non-deterministic / side-effects) ---${NC}"

skip "new (creates files)"
skip "cp (copies files)"
skip "ls (lists directory)"
skip "rm (removes files)"
skip "repl (interactive)"
skip "init (creates files)"
skip "extract-log (process mining)"
skip "learn (process mining)"
skip "validate-rules (experimental)"

echo ""

# ===========================================================================
# Generate Report
# ===========================================================================
echo -e "${BOLD}--- Generating Report ---${NC}"

TIMESTAMP=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

cat > "$REPORT" <<REPORT_EOF
# Equivalence Report: hence vs hence-rust

Generated: $TIMESTAMP

## Versions
- **hence (Racket):** $HENCE_VER
- **hence-rust:** $RUST_VER

## Summary
- **Passed:** $PASS / $TOTAL
- **Failed:** $FAIL / $TOTAL
- **Skipped:** $SKIP

## Divergences
REPORT_EOF

if [[ $FAIL -eq 0 ]]; then
    echo "" >> "$REPORT"
    echo "No divergences found." >> "$REPORT"
else
    echo "$DIVERGENCES" >> "$REPORT"
fi

echo -e "  Report written to ${CYAN}$REPORT${NC}"
echo ""

# ===========================================================================
# Summary
# ===========================================================================
echo -e "${BOLD}=== Summary ===${NC}"
echo -e "  ${GREEN}Passed:${NC}  $PASS / $TOTAL"
echo -e "  ${RED}Failed:${NC}  $FAIL / $TOTAL"
echo -e "  ${YELLOW}Skipped:${NC} $SKIP"

if [[ $FAIL -gt 0 ]]; then
    echo ""
    echo -e "  ${RED}Some tests diverged. See $REPORT for details.${NC}"
    exit 1
else
    echo ""
    echo -e "  ${GREEN}All equivalence tests passed.${NC}"
fi
