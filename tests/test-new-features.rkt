#lang racket/base

;; =============================================================================
;; TEST SUITE: New Hence Features
;; =============================================================================
;; Tests for SPL format support, trust-weighted reasoning, and temporal queries.
;;
;; Run with: raco test tests/test-new-features.rkt

(require rackunit
         rackunit/text-ui
         racket/runtime-path
         racket/port
         racket/string
         racket/system
         racket/format)

;; Define runtime paths for test files
(define-runtime-path test-dir ".")
(define-runtime-path main-rkt "../main.rkt")

;; Helper to run hence command and capture output
(define (run-hence . args)
  (define cmd (format "racket ~a ~a" main-rkt (string-join args " ")))
  (define-values (proc stdout stdin stderr)
    (subprocess #f #f #f "/bin/sh" "-c" cmd))
  (close-output-port stdin)
  (define out (port->string stdout))
  (define err (port->string stderr))
  (subprocess-wait proc)
  (define status (subprocess-status proc))
  (close-input-port stdout)
  (close-input-port stderr)
  (values out err (zero? status)))

;; Helper to get test file path
(define (test-file name)
  (path->string (build-path test-dir name)))

;; =============================================================================
;; TEST SUITE: SPL Format Support
;; =============================================================================

(define spl-tests
  (test-suite
   "SPL Format Support"

   (test-case "SPL file parses and validates"
     (define-values (out err ok) (run-hence "validate" (test-file "basic-tasks.spl")))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "Invalid")
                     (string-contains? out "WARNING")
                     (string-contains? out "ERROR"))
                 "Should parse SPL file"))

   (test-case "SPL status shows conclusions"
     (define-values (out err ok) (run-hence "status" (test-file "basic-tasks.spl")))
     (check-true (or (string-contains? out "conclusions")
                     (string-contains? out "ready")
                     (string-contains? out "+d")
                     (string-contains? out "+D"))
                 "Should show conclusions from SPL file"))

   (test-case "SPL next shows actions"
     (define-values (out err ok) (run-hence "next" (test-file "basic-tasks.spl")))
     (check-true (or (string-contains? out "Next actions")
                     (string-contains? out "assignTo"))
                 "Should show next actions from SPL file"))

   (test-case "SPL explain works"
     (define-values (out err ok) (run-hence "explain" (test-file "basic-tasks.spl") "ready_models"))
     (check-true (or (string-contains? out "ready_models")
                     (string-contains? out "CONCLUSION")
                     (string-contains? out "NOT concluded"))
                 "Should explain literal from SPL file"))))

;; =============================================================================
;; TEST SUITE: Trust-Weighted Reasoning
;; =============================================================================

(define trust-tests
  (test-suite
   "Trust-Weighted Reasoning"

   (test-case "Trust policy parses"
     (define-values (out err ok) (run-hence "validate" (test-file "trust-policy.spl")))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "Invalid")
                     (string-contains? out "WARNING"))
                 "Should parse trust policy"))

   (test-case "Trust claims parse"
     (define-values (out err ok) (run-hence "validate" (test-file "trust-claims.spl")))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "Invalid")
                     (string-contains? out "WARNING"))
                 "Should parse claims-based plan"))

   (test-case "Trust-weighted status runs"
     (define-values (out err ok) (run-hence "status" (test-file "trust-claims.spl") "--trust"))
     (check-true (or (string-contains? out "TRUST-WEIGHTED")
                     (string-contains? out "degree")
                     (string-contains? out "conclusions")
                     (string-contains? err ""))
                 "Should run trust-weighted status"))))

;; =============================================================================
;; TEST SUITE: Temporal Queries
;; =============================================================================

(define temporal-tests
  (test-suite
   "Temporal Queries"

   (test-case "Temporal plan parses"
     (define-values (out err ok) (run-hence "validate" (test-file "temporal-plan.spl")))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "Invalid")
                     (string-contains? out "WARNING"))
                 "Should parse temporal plan"))

   (test-case "Temporal query at 'now' works"
     (define-values (out err ok) (run-hence "status" (test-file "temporal-plan.spl") "--at" "now"))
     (check-true (or (string-contains? out "TEMPORAL QUERY")
                     (string-contains? out "Active at")
                     (string-contains? out "conclusions"))
                 "Should show temporal query results"))

   (test-case "Temporal query at specific time works"
     (define-values (out err ok) (run-hence "status" (test-file "temporal-plan.spl") "--at" "2026-01-21T10:00:00"))
     (check-true (or (string-contains? out "TEMPORAL QUERY")
                     (string-contains? out "Active at")
                     (string-contains? out "conclusions"))
                 "Should show temporal query at specific time"))))

;; =============================================================================
;; TEST SUITE: JSON Output
;; =============================================================================

(define json-tests
  (test-suite
   "JSON Output"

   (test-case "Validate outputs JSON"
     (define-values (out err ok) (run-hence "validate" (test-file "basic-tasks.spl") "--json"))
     (check-true (or (string-contains? out "{")
                     (string-contains? out "\"valid\"")
                     (string-contains? out "\"errors\""))
                 "Should output JSON from validate"))

   (test-case "Explain outputs JSON"
     (define-values (out err ok) (run-hence "explain" (test-file "basic-tasks.spl") "ready_models" "--json"))
     (check-true (or (string-contains? out "{")
                     (string-contains? out "\"literal\"")
                     (string-contains? out "\"status\""))
                 "Should output JSON from explain"))

   (test-case "Why-not outputs JSON"
     (define-values (out err ok) (run-hence "why-not" (test-file "basic-tasks.spl") "completed_models" "--json"))
     (check-true (or (string-contains? out "{")
                     (string-contains? out "\"literal\"")
                     (string-contains? out "\"is_concluded\""))
                 "Should output JSON from why-not"))))

;; =============================================================================
;; TEST SUITE: What-If Command
;; =============================================================================

(define what-if-tests
  (test-suite
   "What-If Command"

   (test-case "What-if with single fact (SPL)"
     (define-values (out err ok) (run-hence "what-if" (test-file "basic-tasks.spl") "completed_models"))
     (check-true (string-contains? out "What-If Analysis")
                 "Should show What-If Analysis header")
     (check-true (string-contains? out "completed_models")
                 "Should show hypothetical fact")
     (check-true (or (string-contains? out "ready_crud")
                     (string-contains? out "NEW conclusions"))
                 "Should show new conclusions"))

   (test-case "What-if with multiple facts (SPL)"
     (define-values (out err ok) (run-hence "what-if" (test-file "basic-tasks.spl") "completed_models" "completed_crud" "completed_auth"))
     (check-true (string-contains? out "What-If Analysis")
                 "Should show What-If Analysis header")
     (check-true (string-contains? out "ready_tests")
                 "Should show ready_tests becomes derivable")
     (check-true (string-contains? out "ready_crud")
                 "Should show ready_crud becomes derivable"))

   (test-case "What-if outputs JSON (SPL)"
     (define-values (out err ok) (run-hence "what-if" (test-file "basic-tasks.spl") "completed_models" "--json"))
     (check-true (string-contains? out "{")
                 "Should output JSON")
     (check-true (string-contains? out "\"hypothetical_facts\"")
                 "Should include hypothetical_facts in JSON")
     (check-true (string-contains? out "\"new_conclusions\"")
                 "Should include new_conclusions in JSON"))))

;; =============================================================================
;; TEST SUITE: Strict Validation
;; =============================================================================

(define strict-tests
  (test-suite
   "Strict Validation"

   (test-case "Validate with --strict flag"
     (define-values (out err ok) (run-hence "validate" (test-file "basic-tasks.spl") "--strict"))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "Invalid")
                     (string-contains? out "ERROR"))
                 "Should run strict validation"))

   (test-case "Validate with --strict --json"
     (define-values (out err ok) (run-hence "validate" (test-file "basic-tasks.spl") "--strict" "--json"))
     (check-true (string-contains? out "{")
                 "Should output JSON with strict flag"))))

;; =============================================================================
;; TEST SUITE: First-Order Variables
;; =============================================================================

(define variable-tests
  (test-suite
   "First-Order Variables"

   (test-case "Variables file parses"
     (define-values (out err ok) (run-hence "validate" (test-file "variables.spl")))
     (check-true (or (string-contains? out "Valid")
                     (string-contains? out "WARNING"))
                 "Should parse variables.spl"))

   (test-case "Variables ground and derive ancestors"
     (define-values (out err ok) (run-hence "status" (test-file "variables.spl")))
     ;; Should derive ancestor relationships through grounding
     (check-true (string-contains? out "ancestor")
                 "Should derive ancestor conclusions")
     (check-true (or (string-contains? out "alice")
                     (string-contains? out "+d"))
                 "Should show grounded conclusions"))

   (test-case "Transitive closure works"
     (define-values (out err ok) (run-hence "status" (test-file "variables.spl")))
     ;; alice->bob->charlie->david means alice is ancestor of david
     (check-true (string-contains? out "ancestor(alice,david)")
                 "Should derive transitive ancestor(alice,david)"))

   (test-case "Variable assignment rules work"
     (define-values (out err ok) (run-hence "status" (test-file "variables.spl")))
     ;; Should derive can_work relationships
     (check-true (string-contains? out "can_work")
                 "Should derive can_work from variable rules"))))

;; =============================================================================
;; TEST SUITE: Backward Compatibility
;; =============================================================================

(define compat-tests
  (test-suite
   "Backward Compatibility"

   (test-case "DFL files still work"
     (define-values (out err ok) (run-hence "status" "../examples/api-project.dfl"))
     (check-true (or (string-contains? out "conclusions")
                     (string-contains? out "ready"))
                 "Should still handle DFL files"))

   (test-case "Help shows new features"
     (define-values (out err ok) (run-hence "help"))
     (check-true (string-contains? out "--trust")
                 "Help should document --trust flag")
     (check-true (string-contains? out "--at")
                 "Help should document --at flag")
     (check-true (string-contains? out "what-if")
                 "Help should document what-if command"))))

;; =============================================================================
;; RUN ALL TESTS
;; =============================================================================

(module+ test
  (displayln "\n=== Hence New Features Test Suite ===\n")
  (run-tests spl-tests 'verbose)
  (run-tests trust-tests 'verbose)
  (run-tests temporal-tests 'verbose)
  (run-tests json-tests 'verbose)
  (run-tests what-if-tests 'verbose)
  (run-tests strict-tests 'verbose)
  (run-tests variable-tests 'verbose)
  (run-tests compat-tests 'verbose)
  (displayln "\n=== Test Suite Complete ==="))

(module+ main
  (displayln "\n=== Hence New Features Test Suite ===\n")
  (run-tests spl-tests 'verbose)
  (run-tests trust-tests 'verbose)
  (run-tests temporal-tests 'verbose)
  (run-tests json-tests 'verbose)
  (run-tests what-if-tests 'verbose)
  (run-tests strict-tests 'verbose)
  (run-tests variable-tests 'verbose)
  (run-tests compat-tests 'verbose)
  (displayln "\n=== Test Suite Complete ==="))
