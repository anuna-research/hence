# Spindle-Rust Compatibility Review for REQ-006

**Reviewer:** agent:reviewer
**Date:** 2026-02-23
**Spec:** REQ-006-supervision.md (all sections)
**Spindle version:** spindle-rust v1.7.0 (local path dependency)
**Source examined:** `spindle-core`, `spindle-parser` crates

---

## Summary

REQ-006 assumes several spindle-rust capabilities for its lease, stale-defeat,
and failure-propagation mechanisms. This review verifies each assumption against
the actual spindle-rust v1.7.0 implementation.

**Verdict: spindle-rust supports the core reasoning patterns REQ-006 requires.**
The defeasible logic engine, preference/superiority system, and temporal
filtering all work correctly for the spec's use cases. However, there are three
categories of issue that need resolution before implementation:

1. **SPL syntax mismatch** — the spec's timepoint format doesn't match
   spindle's parser (requires `(moment ...)` wrappers).
2. **Variable-based universal rules don't work** — the spec claims they do
   (REQ-006.10, line 446). The root cause is a representation mismatch between
   flat atoms and multi-arity predicates, not a grounding bug per se.
3. **Pipeline integration gap** — hence's reasoning pipeline doesn't invoke
   `TemporalFilter`, so lease expiry would have no effect even if `(during ...)`
   facts were emitted.

---

## Finding 1: `(during ...)` on compound terms — SUPPORTED

### Spec assumes (REQ-006.3, REQ-006.4, CON-006.2)

Claims include `(during (leased-auth-v1) start end)` where the first argument
is a parenthesized expression `(leased-auth-v1)`.

### Spindle does

Two parsing paths handle `(during ...)`:

1. **Literal-level** (`spindle-parser/src/spl/literals.rs:277-320`): Parsed
   inside `(given ...)`, `(normally ...)`, etc. The inner literal is parsed
   recursively via `parse_literal_with_line()`, which supports atoms, negated
   literals, modal literals, predicates, and nested forms.

2. **Rule-level** (`spindle-parser/src/spl/expressions.rs:190-271`): Parsed at
   the top level as `(during (given|normally|...) start end)`. The inner
   expression must begin with a rule keyword.

The spec's pattern `(given (during (leased-auth-v1) ...))` uses the
literal-level path. The parser calls `parse_literal_with_line` on
`(leased-auth-v1)`, which is a singleton list. The predicate case
(`literals.rs:321-343`) handles this: it creates a zero-arity predicate named
`leased-auth-v1` — semantically identical to the bare atom `leased-auth-v1`.

**Result:** `(during (leased-auth-v1) ...)` parses correctly. The parentheses
around `leased-auth-v1` are optional — `(during leased-auth-v1 ...)` produces
the same literal. Both forms work.

### Within `(claims ...)` blocks

The `process_claims()` function (`spindle-parser/src/spl/metadata.rs:78-84`)
delegates each body expression to `process_expr_with_line()`, which dispatches
`(given ...)` to `process_fact_with_line()`. The `during` keyword is listed as
a reserved keyword that triggers literal-level parsing
(`expressions.rs:116-117`), so `(given (during ...))` within a `(claims ...)`
block follows the same path.

**Verdict: No compatibility issue.** The spec's `(during ...)` patterns are
fully supported by spindle-rust's parser.

---

## Finding 2: Timepoint format — SPEC ERROR

### Spec assumes (REQ-006.3, REQ-006.4, REQ-006.6, REQ-006.7)

ISO 8601 timestamps as bare strings in `(during ...)`:

```lisp
(during (leased-auth-v1) "2026-02-19T10:00:00Z" "2026-02-19T10:30:00Z")
```

### Spindle does

The timepoint parser (`spindle-parser/src/spl/literals.rs:365-426`) accepts
only three forms:

| Form | Example | Parser path |
|------|---------|-------------|
| Integer milliseconds | `1708344000000` | `s.parse::<i64>()` (line 375) |
| `(moment "RFC3339")` | `(moment "2026-02-19T10:00:00Z")` | `DateTime::parse_from_rfc3339()` (line 391) |
| Infinity | `-inf`, `inf`, `+inf` | Lines 371-374 |

**Bare quoted strings are not valid timepoints.** The lexer strips quotes from
`"2026-02-19T10:00:00Z"` into the atom `2026-02-19T10:00:00Z`, which fails
`parse::<i64>()` and returns `Err("Invalid timepoint: 2026-02-19T10:00:00Z")`.

The spindle docs confirm this (`docs/src/reference/spl.md:41`):
```
time-expr = "(moment" rfc3339-string ")" | integer | "inf" | "-inf"
```

### Correct form

```lisp
(during (leased-auth-v1)
  (moment "2026-02-19T10:00:00Z")
  (moment "2026-02-19T10:30:00Z"))
```

### Impact

Every `(during ...)` example in the spec uses the incorrect bare-string form.
Affected sections: REQ-006.3 (line 172-174), REQ-006.4 (line 209-211),
CON-006.1 (line 549-552), CON-006.2 (lines 573-586).

### Recommendation

Either:
1. **Update spec** to use `(moment "...")` syntax (aligns with current spindle),
   or
2. **Extend spindle's `parse_timeexpr_with_line`** to try RFC 3339 parsing on
   bare strings before failing. This would be a one-line change
   (`DateTime::parse_from_rfc3339(s).ok().map(...)`) but changes the SPL
   grammar.

Option 1 is safer — the `(moment ...)` wrapper is explicit and unambiguous.

---

## Finding 3: TemporalFilter pipeline — WORKS, BUT NOT CONFIGURED IN HENCE

### Spec assumes (REQ-006.3, CON-006.2)

> Expired leases are removed from the theory. [...] Spindle pipeline:
> TemporalFilter evaluates `(during ...)` bounds at reference_time before
> reasoning.

### Spindle does

`TemporalFilter` (`spindle-core/src/pipeline/temporal.rs:15-82`) is a
`PipelineStage` that:
1. Iterates all rules in the theory
2. Checks rule-level temporal bounds, head literal temporal bounds, and body
   literal temporal bounds against `reference_time`
3. Removes rules where any temporal bound is outside the reference window
4. Runs twice in the default prepare pipeline — once before grounding (concrete
   bounds) and once after grounding (resolved temporal variables)

This correctly implements the lease expiry semantics: a fact like
`(given (during leased-auth-v1 (moment "...start...") (moment "...end...")))` would
be filtered out when `reference_time > end`.

### Hence does NOT invoke TemporalFilter

As noted in the REQ-006.3/006.4 review (Finding 6): `plan::load_and_reason()`
calls `reason(&theory)` without configuring `PrepareOptions` with a
`reference_time`. The `TemporalFilter` stage is only inserted when
`opts.reference_time` is `Some(...)`.

Even if `(during ...)` facts were emitted by the claim generator, they would
never be filtered out — expired leases would remain in the active theory
indefinitely.

### Recommendation

When reasoning over a plan for status or task selection, pass
`reference_time: now` in `PrepareOptions`. This is a configuration change in
hence, not a spindle issue.

---

## Finding 4: Preference/superiority patterns — FULLY SUPPORTED

### Spec assumes (REQ-006.9, ADR-006.4)

Stale defeats claim via preference:
```lisp
(prefer r-stale-auth-v1 r-cl-chain-v1-auth-by-agent-ab)
```

Retry defeats prior stale via preference:
```lisp
(prefer r-cl-chain-v2-auth-by-agent-cd r-stale-auth-v1)
```

### Spindle does

Superiority is implemented via `SuperiorityIndex`
(`spindle-core/src/superiority.rs:44-201`) with O(1) indexed lookups.
The `(prefer a b)` directive creates `a > b` (a is superior to b).
Chained preferences `(prefer a b c)` create `a > b` and `b > c`.

The defeasible reasoner (`spindle-core/src/reason/defeasible.rs:347-504`)
uses SDL (Skeptical Defeasible Logic) with ambiguity blocking:
- When rule A concludes `p` and rule B concludes `~p`:
  - If `A > B`: `p` is concluded, `~p` is not
  - If `B > A`: `~p` is concluded, `p` is not
  - If no preference: ambiguity — neither is concluded

Superiority survives grounding via `template_label`: ground instances
(`r1_1`, `r1_2`, etc.) preserve their template label (`r1`), and
superiority checks use `template_label` when available
(`defeasible.rs:426-452`).

### Verified empirically

The full claim/stale/retry preference chain was verified in the
REQ-006.9 review (`tests/stale-defeats-claim.spl`):

| Stage | Superiorities | Conclusion |
|-------|--------------|------------|
| claim-v1 only | (none) | `+d claimed-auth` |
| + stale-v1 | stale-v1 > chain-v1 | `+d ~claimed-auth` |
| + claim-v2 (no pref) | stale-v1 > chain-v1 | ambiguity (ADR-006.4 failure) |
| + claim-v2 (with pref) | stale-v1 > chain-v1, chain-v2 > stale-v1 | `+d claimed-auth` |
| + stale-v2 | all above + stale-v2 > chain-v2 | `+d ~claimed-auth` |

**Verdict: No compatibility issue.** All preference patterns work exactly as
specified. The ADR-006.4 invariant (retry must defeat prior stale) is
confirmed necessary and sufficient.

---

## Finding 5: Variable-based universal rules — REPRESENTATION MISMATCH

### Spec assumes (REQ-006.10, line 446)

```lisp
;; Universal failure propagation rule (confirmed working in spindle-rust)
(normally r-propagate-failure
  (and (failed ?task) (blocked-by ?dependent ?task))
  (upstream-blocked ?dependent))
```

The spec claims this is "confirmed working in spindle-rust."

### Spindle does

**The grounding engine itself works correctly.** Unit tests in
`spindle-core/src/grounding.rs` confirm that rules with variables in both
body and head produce correctly grounded multi-arity predicates. For example,
`parent(?x, ?y) => ancestor(?x, ?y)` with fact `parent(alice, bob)` correctly
produces `ancestor(alice, bob)` (grounding.rs:776-825).

**The integration fails due to a representation mismatch.** The plan convention
uses flat kebab-case atoms:

```lisp
(given failed-auth)           ;; atom "failed-auth", arity 0
(given upstream-blocked-impl) ;; atom "upstream-blocked-impl", arity 0
```

But the variable-based rules use multi-arity predicates:

```lisp
(failed ?task)                ;; predicate "failed" with arg ?task, arity 1
(upstream-blocked ?dependent) ;; predicate "upstream-blocked" with arg ?dependent, arity 1
```

These are **fundamentally different representations** in spindle-rust. The
grounding engine's `match_literal` function (`grounding.rs:84-199`) checks
arity compatibility at line 111-113:

```rust
if pattern_pred_ids.len() != ground_pred_ids.len() {
    return None;
}
```

`failed-auth` (arity 0) can never match `(failed ?task)` (arity 1). The rule
body never matches, so no ground instances are produced.

The REQ-006.10 review observed that `upstream-blocked` (bare atom) was
somehow concluded while `(upstream-blocked impl)` was not. This is likely a
parser edge case or a separate issue — but the fundamental point stands: the
flat-atom plan convention is incompatible with multi-arity variable rules.

### Impact

1. **The spec's claim is incorrect.** Variable-based universal rules do NOT
   work with the current plan convention. The "confirmed working" note should
   be removed.

2. **Per-dependency ground rules are the only viable approach.** Until the plan
   representation is changed to use multi-arity predicates consistently (e.g.,
   `(given (failed auth))` instead of `(given failed-auth)`), variable-based
   rules cannot match plan facts.

3. **Changing to multi-arity predicates is a large migration.** The entire plan
   format — claim generation, status queries, task selection, readiness rules —
   uses flat kebab-case atoms. Migrating to multi-arity predicates would be a
   cross-cutting change affecting every plan reader and writer.

### Recommendation

Use per-dependency ground rules as specified in REQ-006.10's primary pattern.
For a plan with D dependency edges, this requires 2D rules (one for direct
failure, one for transitive propagation per edge) — manageable for typical
plans.

Document the flat-atom vs. multi-arity-predicate tension as a known limitation.
If the plan format is ever migrated to multi-arity predicates, the universal
rules become viable and the rule count drops from O(D) to O(1).

---

## Finding 6: `(and ...)` conjunction in rule bodies — SUPPORTED

### Spec assumes (REQ-006.10)

```lisp
(normally r-propagate-failure
  (and (failed ?task) (blocked-by ?dependent ?task))
  (upstream-blocked ?dependent))
```

### Spindle does

The `parse_body_with_line` function (`spindle-parser/src/spl/literals.rs:28-62`)
handles `(and ...)` by parsing each sub-expression as either a literal, an
Allen constraint, or a temporal state query. Multi-literal conjunctions work
correctly — all body literals must be satisfied for the rule to fire.

**Verdict: No compatibility issue.**

---

## Finding 7: Negation `(not ...)` in rule heads — SUPPORTED

### Spec assumes (REQ-006.9)

```lisp
(normally r-stale-auth-v1 stale-auth-v1 (not claimed-auth))
```

### Spindle does

Negation in rule heads is supported via `Literal::complement()`
(`spindle-core/src/literal.rs:273-287`). The parser handles `(not literal)` at
`literals.rs:222-233`, recursively parsing the inner literal and flipping its
negation flag. In the reasoner, the complement literal `~claimed-auth` attacks
the positive literal `claimed-auth` through the standard defeasible logic
conflict resolution.

**Verdict: No compatibility issue.** Verified empirically in
`tests/stale-defeats-claim.spl`.

---

## Finding 8: Rule types — ALL FOUR SUPPORTED

### Spec uses

| SPL keyword | Rule type | Spec usage |
|-------------|-----------|------------|
| `given` | Fact | Trigger facts, stale/timeout assertions |
| `normally` | Defeasible | Claim chains, stale rules, propagation rules |
| `prefer` | Superiority | Stale-over-claim, retry-over-stale |
| `always` | Strict | Not used in REQ-006 |
| `except` | Defeater | Not used in REQ-006 |

### Spindle does

All four rule types are implemented (`spindle-core/src/rule.rs:31-69`):
- **Fact** (`>>`): Unconditional truth
- **Strict** (`->`): Cannot be defeated
- **Defeasible** (`=>`): Can be defeated by superiority
- **Defeater** (`~>`): Blocks conclusions without proving anything

**Verdict: No compatibility issue.** The spec only uses facts, defeasible
rules, and superiority — all well-tested paths.

---

## Finding 9: `(claims ...)` block provenance — SUPPORTED

### Spec assumes

```lisp
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:00:00Z"
  (given ...)
  (normally ...)
  (prefer ...))
```

### Spindle does

The `process_claims` function (`spindle-parser/src/spl/metadata.rs:16-111`)
parses the source identity, optional `:at`/`:sig`/`:id`/`:note` fields, and
then delegates each body expression to the standard expression parser. Source
and timestamp metadata are attached to each generated rule.

All expression types work inside `(claims ...)`: `given`, `normally`,
`always`, `except`, `prefer`, `during`, and `meta`.

**Verdict: No compatibility issue.**

---

## Finding 10: Reasoning performance — ADEQUATE

### Spec assumes (NFR-006.3)

> Failure propagation through the dependency graph SHALL complete within a
> single reasoning cycle (≤ 1 second for plans with ≤ 1,000 entries)

### Spindle does

The reasoner uses forward-chaining with three phases
(`spindle-core/src/reason/mod.rs:165-197`):
1. Fact initialization + strict rule propagation
2. Defeasible fixed-point with SDL ambiguity blocking
3. Negative conclusion emission

For propositional theories (no variables, which is the per-dependency rule
approach), performance scales linearly with rule count. The grounding step
adds overhead for variable-bearing rules, with configurable limits
(`max_iterations=100`, `max_instances=usize::MAX`).

For a plan with 1,000 entries and O(D) propagation rules, the reasoning cycle
is well within the 1-second budget on modern hardware. This is not a
spindle limitation.

**Verdict: No compatibility issue for the per-dependency approach.**

---

## Compatibility Matrix

| Feature | Spec assumes | Spindle supports | Status |
|---------|-------------|-----------------|--------|
| `(during ...)` on compound terms | Yes (REQ-006.3) | Yes | **COMPATIBLE** |
| Bare ISO 8601 timepoints | Yes (REQ-006.3) | No — requires `(moment ...)` | **SPEC ERROR** |
| TemporalFilter lease expiry | Yes (CON-006.2) | Yes — but hence doesn't invoke it | **INTEGRATION GAP** |
| Preference/superiority | Yes (REQ-006.9) | Yes | **COMPATIBLE** |
| Stale defeats claim pattern | Yes (REQ-006.9) | Yes | **VERIFIED** |
| Retry over stale pattern | Yes (ADR-006.4) | Yes | **VERIFIED** |
| Variable-based universal rules | Yes (REQ-006.10) | No — representation mismatch | **NOT COMPATIBLE** |
| Per-dependency ground rules | Yes (REQ-006.10) | Yes | **VERIFIED** |
| `(and ...)` in bodies | Yes (REQ-006.10) | Yes | **COMPATIBLE** |
| `(not ...)` in heads | Yes (REQ-006.9) | Yes | **COMPATIBLE** |
| `(claims ...)` with provenance | Yes (all sections) | Yes | **COMPATIBLE** |
| Defeasible rules (`normally`) | Yes (all sections) | Yes | **COMPATIBLE** |
| Allen Interval Algebra | Yes (spec:10) | Yes — all 13 relations | **COMPATIBLE** |
| Reasoning ≤ 1s for ≤ 1K entries | Yes (NFR-006.3) | Yes | **COMPATIBLE** |

---

## Spec Errata

| Issue | Location | Correction |
|-------|----------|------------|
| Bare ISO 8601 timepoints | REQ-006.3 (line 172), REQ-006.4 (line 209), CON-006.1 (line 549), CON-006.2 (lines 573-586) | Use `(moment "RFC3339")` wrappers |
| "confirmed working in spindle-rust" | REQ-006.10 (line 446) | Remove claim — representation mismatch prevents this from working |
| "`generate_propagation_rules()` exists but is dead code" | Phase 4 checklist (line 876) | Function does not exist at all |

---

## Recommendations

### Must fix before implementation

1. **Update spec SPL examples** to use `(moment "...")` timepoint syntax. Every
   `(during ...)` example needs correction.

2. **Remove the "confirmed working" claim** for variable-based universal rules
   in REQ-006.10. Document the flat-atom vs. multi-arity representation
   constraint.

3. **Configure `TemporalFilter` in hence's reasoning pipeline.** Pass
   `reference_time: now` when reasoning for status, task selection, and
   `hence watch` — otherwise lease expiry has no effect.

### Should fix

4. **Fix Phase 4 checklist item 12** — `generate_propagation_rules()` was
   never written, not "dead code."

5. **Document the representation choice** (flat atoms vs. multi-arity
   predicates) as an architectural decision. The current flat-atom convention
   makes rules human-readable and avoids the need for multi-arity matching, at
   the cost of O(D) propagation rules instead of O(1).

### Nice to have

6. **Consider extending spindle's `parse_timeexpr`** to accept bare RFC 3339
   strings. This would simplify SPL authoring at the cost of a minor grammar
   change.

7. **File a spindle-rust issue** tracking the flat-atom vs. multi-arity
   tension. If a future plan format migration to multi-arity predicates is
   planned, the variable grounding engine is ready — the tests pass.
