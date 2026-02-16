; SPDX-License-Identifier: AGPL-3.0-or-later
; Copyright (c) 2026 Anuna Research

#lang racket/base

(require rackunit
         rackunit/text-ui
         racket/file
         racket/port
         racket/string
         racket/list
         racket/runtime-path
         json
         spindle
         "../main.rkt")

(define-runtime-path example-plan "../examples/api-project.dfl")
(define-runtime-path require-test-plan "fixtures/require-test.dfl")
(define-runtime-path common-facts-plan "fixtures/common-facts.dfl")
(define-runtime-path no-common-facts-plan "fixtures/no-common-facts.dfl")
(define-runtime-path spl-lifecycle-plan "fixtures/spl-lifecycle-test.spl")
(define-runtime-path chain-cancellation-plan "fixtures/chain-cancellation-test.spl")

;; Helper to capture stdout
(define (capture-output thunk)
  (define out (open-output-string))
  (parameterize ([current-output-port out])
    (thunk))
  (get-output-string out))

;; Helper to create temp plan file
(define (with-temp-plan thunk)
  (define temp-file (make-temporary-file "hence-test-~a.dfl"))
  (copy-file example-plan temp-file #t)
  (dynamic-wind
    void
    (λ () (thunk temp-file))
    (λ () (delete-file temp-file))))

;; Helper to create temp SPL plan file
(define (with-temp-spl-plan thunk)
  (define temp-file (make-temporary-file "hence-test-~a.spl"))
  (copy-file spl-lifecycle-plan temp-file #t)
  (dynamic-wind
    void
    (λ () (thunk temp-file))
    (λ () (delete-file temp-file))))

;; Helper to create temp SPL plan file for chain cancellation tests
(define (with-chain-cancellation-plan thunk)
  (define temp-file (make-temporary-file "hence-chain-test-~a.spl"))
  (copy-file chain-cancellation-plan temp-file #t)
  (dynamic-wind
    void
    (λ () (thunk temp-file))
    (λ () (delete-file temp-file))))

;; =============================================================================
;; Tests
;; =============================================================================

(define hence-tests
  (test-suite
   "hence CLI tests"

   (test-suite
    "Plan parsing and validation"

    (test-case "validate accepts valid plan"
      (define output (capture-output (λ () (cmd-validate (path->string example-plan)))))
      (check-true (string-contains? output "Valid")))

    (test-case "validate rejects invalid plan"
      ;; Test that invalid DFL raises an exception
      (check-exn exn:fail?
                 (λ () (parse-dfl "invalid: {{{{ missing rule")))))

   (test-suite
    "Reasoning"

    (test-case "status shows conclusions"
      (define output (capture-output (λ () (cmd-status (path->string example-plan)))))
      (check-true (string-contains? output "Definite conclusions:"))
      (check-true (string-contains? output "Defeasible conclusions:"))
      (check-true (string-contains? output "+D task_models"))
      (check-true (string-contains? output "+d ready_models")))

    (test-case "next shows available actions"
      (define output (capture-output (λ () (cmd-next (path->string example-plan)))))
      (check-true (string-contains? output "Next actions:"))
      (check-true (string-contains? output "assignTo_models_coder"))
      (check-true (string-contains? output "assignTo_auth_security")))

    (test-case "assign shows agent assignments"
      (define output (capture-output (λ () (cmd-assign (path->string example-plan)))))
      (check-true (string-contains? output "Agent assignments:"))
      (check-true (string-contains? output "assignTo_models_coder"))
      (check-true (string-contains? output "assignTo_decompose_architect"))))

   (test-suite
    "Task completion"

    (test-case "complete adds fact and updates reasoning"
      (with-temp-plan
       (λ (temp-file)
         ;; Initially crud is not ready
         (define before (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? before "+d ready_crud"))

         ;; Complete models
         (cmd-complete temp-file "models" "coder")

         ;; Now crud should be ready
         (define after (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? after "+d ready_crud"))
         (check-true (string-contains? after "+D completed_models")))))

    (test-case "block adds blocking fact"
      (with-temp-plan
       (λ (temp-file)
         (define output (capture-output (λ () (cmd-block temp-file "models" "waiting for review" "coder"))))
         (check-true (string-contains? output "blocked_models"))))))

   (test-suite
    "Explanations"

    (test-case "explain shows derivation for concluded literal"
      (define output (capture-output (λ () (cmd-explain (path->string example-plan) "ready_models"))))
      (check-true (string-contains? output "Explanation for"))
      (check-true (string-contains? output "Derivation"))
      (check-true (string-contains? output "r40")))

    (test-case "explain indicates when literal is not concluded"
      (define output (capture-output (λ () (cmd-explain (path->string example-plan) "ready_tests"))))
      (check-true (string-contains? output "NOT concluded")))

    (test-case "why-not shows missing prerequisites"
      (define output (capture-output (λ () (cmd-why-not (path->string example-plan) "ready_tests"))))
      (check-true (string-contains? output "Why not:"))
      (check-true (string-contains? output "completed_crud"))
      (check-true (string-contains? output "Missing:")))

    (test-case "why-not indicates when literal is actually concluded"
      (define output (capture-output (λ () (cmd-why-not (path->string example-plan) "ready_models"))))
      (check-true (string-contains? output "IS concluded"))))

   (test-suite
    "Abductive reasoning"

    (test-case "require shows needed facts for unprovable literal"
      (define output (capture-output (λ () (cmd-require (path->string example-plan) "ready_tests"))))
      (check-true (string-contains? output "Requirements for"))
      (check-true (string-contains? output "completed_crud"))
      (check-true (string-contains? output "completed_auth")))

    (test-case "require indicates when literal is already provable"
      (define output (capture-output (λ () (cmd-require (path->string example-plan) "ready_models"))))
      (check-true (string-contains? output "already provable"))))

   (test-suite
   "Trace"

    (test-case "trace shows full reasoning"
      (define output (capture-output (λ () (cmd-trace (path->string example-plan)))))
      (check-true (string-contains? output "Full Reasoning Trace"))
      (check-true (string-contains? output "Facts:"))
      (check-true (string-contains? output "Rules:"))
      (check-true (string-contains? output "Superiorities:"))
      (check-true (string-contains? output "Conclusions:"))))

   (test-suite
    "JSON and agent filtering"

    (test-case "next JSON includes list of actions"
      (define output (capture-output (λ () (cmd-next-json (path->string example-plan)))))
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-true (hash-has-key? parsed 'next_actions))
      (check-true (list? (hash-ref parsed 'next_actions))))

    (test-case "status JSON includes definite and defeasible"
      (define output (capture-output (λ () (cmd-status-json (path->string example-plan)))))
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-true (hash-has-key? parsed 'definite))
      (check-true (hash-has-key? parsed 'defeasible))
      (check-true (list? (hash-ref parsed 'definite)))
      (check-true (list? (hash-ref parsed 'defeasible))))

    (test-case "assign JSON includes assignments list"
      (define output (capture-output (λ () (cmd-assign-json (path->string example-plan)))))
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-true (hash-has-key? parsed 'assignments))
      (check-true (list? (hash-ref parsed 'assignments))))

    (test-case "agent filtered next JSON only shows agent actions"
      (define output (capture-output (λ () (cmd-next-agent-json (path->string example-plan) "coder"))))
      (define parsed (string->jsexpr output))
      (define actions (hash-ref parsed 'next_actions))
      (check-true (list? actions))
      (check-true (and (not (null? actions))
                       (for/and ([a actions])
                         (or (string-contains? a "_coder")
                             (string-contains? a "-coder"))))))

    (test-case "agent filtered assign JSON only shows agent assignments"
      (define output (capture-output (λ () (cmd-assign-agent-json (path->string example-plan) "coder"))))
      (define parsed (string->jsexpr output))
      (define assignments (hash-ref parsed 'assignments))
      (check-true (list? assignments))
      (check-true (and (not (null? assignments))
                       (for/and ([a assignments])
                         (or (string-contains? a "_coder")
                             (string-contains? a "-coder"))))))

    (test-case "board JSON includes columns"
      (define output (capture-output (λ () (cmd-board-json (path->string example-plan)))))
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-true (hash-has-key? parsed 'backlog))
      (check-true (hash-has-key? parsed 'ready))
      (check-true (hash-has-key? parsed 'in_progress))
      (check-true (hash-has-key? parsed 'blocked))
      (check-true (hash-has-key? parsed 'done))))

   (test-suite
    "Workflow integration"

    (test-case "full workflow: complete tasks in order"
      (with-temp-plan
       (λ (temp-file)
         ;; Step 1: models and auth are ready
         (define step1 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step1 "assignTo_models_coder"))
         (check-true (string-contains? step1 "assignTo_auth_security"))
         (check-false (string-contains? step1 "assignTo_crud_coder"))

         ;; Step 2: complete models -> crud becomes ready
         (cmd-complete temp-file "models" "coder")
         (define step2 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step2 "assignTo_crud_coder"))
         (check-false (string-contains? step2 "assignTo_tests_coder"))

         ;; Step 3: complete auth -> still need crud for tests
         (cmd-complete temp-file "auth" "security")
         (define step3 (capture-output (λ () (cmd-next temp-file))))
         (check-false (string-contains? step3 "assignTo_tests_coder"))

         ;; Step 4: complete crud -> tests becomes ready
         (cmd-complete temp-file "crud" "coder")
         (define step4 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step4 "assignTo_tests_coder"))

         ;; Step 5: complete tests -> review becomes ready
         (cmd-complete temp-file "tests" "coder")
         (define step5 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step5 "assignTo_review_security"))))))))

;; =============================================================================
;; Process Mining Tests (REQ-001)
;; =============================================================================

(define-runtime-path demo-plan "../plans/demo-multi-agent.dfl")

(define mining-tests
  (test-suite
   "Process Mining Tests"

   (test-case "extract-log produces event log from DFL"
     (define output (capture-output
                     (λ () (cmd-extract-log (list (path->string demo-plan))
                                            #:format "summary"))))
     (check-true (string-contains? output "Event Log Summary"))
     (check-true (string-contains? output "Cases: 1")))

   (test-case "learn mines rules from traces"
     (define output (capture-output
                     (λ () (cmd-learn (list (path->string demo-plan))
                                      #:format "summary"))))
     (check-true (string-contains? output "Mining Results"))
     (check-true (string-contains? output "Rules learned:")))

   (test-case "validate-rules compares learned vs existing"
     (define output (capture-output
                     (λ () (cmd-validate-rules (list (path->string demo-plan))
                                               (path->string demo-plan)))))
     (check-true (string-contains? output "Validation Report"))
     (check-true (string-contains? output "Coverage:")))

   (test-case "abstract-predicate handles naming conventions"
     (define-values (act1 bindings1) (abstract-predicate "done_auth"))
     (check-equal? act1 "done")
     (check-equal? (hash-ref bindings1 "task") "auth")

     (define-values (act2 bindings2) (abstract-predicate "assignTo_task_agent"))
     (check-equal? act2 "assignTo")
     (check-equal? (hash-ref bindings2 "task") "task")
     (check-equal? (hash-ref bindings2 "agent") "agent")

     (define-values (act3 bindings3) (abstract-predicate "simple"))
     (check-equal? act3 "simple")
     (check-equal? (hash-count bindings3) 0))))

;; =============================================================================
;; Abductive Planning Tests (REQ-002)
;; =============================================================================

(define abductive-tests
  (test-suite
   "Abductive Planning Tests"

   (test-suite
    "Defeater display"

    (test-case "require shows defeaters that could block goal"
      (define output (capture-output
                      (λ () (cmd-require (path->string require-test-plan) "deployed"))))
      (check-true (string-contains? output "Defeated by:"))
      (check-true (string-contains? output "¬ready")))

    (test-case "require shows via rules for each path"
      (define output (capture-output
                      (λ () (cmd-require (path->string require-test-plan) "deployed"))))
      (check-true (string-contains? output "Via rules:"))
      (check-true (string-contains? output "r1"))
      (check-true (string-contains? output "r2"))))

   (test-suite
    "Verbose flag"

    (test-case "verbose shows rule annotations"
      (define output (capture-output
                      (λ () (cmd-require (path->string example-plan) "ready_tests" #:verbose #t))))
      ;; Verbose output should show annotations or at least more details
      (check-true (or (string-contains? output "description")
                      (string-contains? output "Via rules:"))))

    (test-case "non-verbose hides detailed annotations"
      (define output (capture-output
                      (λ () (cmd-require (path->string example-plan) "ready_tests" #:verbose #f))))
      ;; Standard output shows requirements
      (check-true (string-contains? output "Requirements for"))))

   (test-suite
    "Assume flag"

    (test-case "assume removes facts from path requirements"
      (define normal-output (capture-output
                             (λ () (cmd-require (path->string require-test-plan) "deployed"))))
      (check-true (string-contains? normal-output ">> tested"))
      (check-true (string-contains? normal-output ">> approved"))

      ;; With assume, tested should not appear in path requirements
      (define assumed-output (capture-output
                              (λ () (cmd-require (path->string require-test-plan) "deployed"
                                                 #:assume '("tested")))))
      (check-true (string-contains? assumed-output ">> approved"))
      ;; tested won't appear with >> prefix in path facts
      (check-false (string-contains? assumed-output ">> tested"))))

   (test-suite
    "JSON output"

    (test-case "JSON format produces valid JSON"
      (define output (capture-output
                      (λ () (cmd-require-json (path->string require-test-plan) "deployed"))))
      ;; Should be parseable as JSON
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-true (hash-has-key? parsed 'goal))
      (check-equal? (hash-ref parsed 'goal) "deployed"))

    (test-case "JSON includes paths and defeated_by"
      (define output (capture-output
                      (λ () (cmd-require-json (path->string require-test-plan) "deployed"))))
      (define parsed (string->jsexpr output))
      (check-true (hash-has-key? parsed 'paths))
      (check-true (list? (hash-ref parsed 'paths)))
      ;; Each path should have facts and defeated_by
      (define paths (hash-ref parsed 'paths))
      (check-true (> (length paths) 0))
      (define first-path (first paths))
      (check-true (hash-has-key? first-path 'facts))
      (check-true (hash-has-key? first-path 'defeated_by))))

   (test-suite
    "Common facts"

    (test-case "shows common facts when multiple paths share requirements"
      (define output (capture-output
                      (λ () (cmd-require (path->string common-facts-plan) "deployed"))))
      (check-true (string-contains? output "Common to all paths:"))
      (check-true (string-contains? output "tested")))

    (test-case "shows (none) when paths have no shared facts"
      (define output (capture-output
                      (λ () (cmd-require (path->string no-common-facts-plan) "deployed"))))
      ;; Should show (none) when there are no common facts
      (check-true (string-contains? output "Common to all paths: (none)"))))))

;; =============================================================================
;; SPL Lifecycle Tests (BUG-003.1 regression)
;; =============================================================================

(define spl-lifecycle-tests
  (test-suite
   "SPL Lifecycle Tests (BUG-003.1 regression)"

   (test-suite
    "SPL format detection"

    (test-case "SPL files use kebab-case naming"
      ;; Verify the fixture uses kebab-case
      (define output (capture-output (λ () (cmd-status (path->string spl-lifecycle-plan)))))
      (check-true (string-contains? output "task-alpha"))
      (check-true (string-contains? output "ready-alpha"))
      (check-false (string-contains? output "task_alpha"))))

   (test-suite
    "SPL claim command"

    (test-case "claim works with SPL kebab-case naming"
      (with-temp-spl-plan
       (λ (temp-file)
         ;; Claim alpha task
         (define output (capture-output (λ () (cmd-claim temp-file "alpha" "system"))))
         ;; New chain pattern uses claim-v1-alpha
         (check-true (string-contains? output "claim-v1-alpha"))
         ;; And derives claimed-alpha via chain
         (check-true (string-contains? output "claimed-alpha"))

         ;; Verify claimed-alpha is derived with kebab-case
         (define status (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status "claimed-alpha"))
         (check-false (string-contains? status "claimed_alpha"))))))

   (test-suite
    "SPL complete command"

    (test-case "complete works with SPL kebab-case naming"
      (with-temp-spl-plan
       (λ (temp-file)
         ;; Complete alpha task
         (define output (capture-output (λ () (cmd-complete temp-file "alpha" "tester"))))
         (check-true (string-contains? output "completed-alpha"))

         ;; Verify the fact was added with kebab-case
         (define status (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status "completed-alpha"))
         (check-false (string-contains? status "completed_alpha")))))

    (test-case "complete enables dependent tasks in SPL"
      (with-temp-spl-plan
       (λ (temp-file)
         ;; Before: beta is not ready
         (define before (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? before "+d ready-beta"))

         ;; Complete alpha
         (cmd-complete temp-file "alpha" "tester")

         ;; After: beta should be ready
         (define after (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? after "+d ready-beta"))))))

   (test-suite
    "SPL full workflow"

    (test-case "complete tasks in order with SPL"
      (with-temp-spl-plan
       (λ (temp-file)
         ;; Step 1: alpha is ready
         (define step1 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step1 "assign-alpha-tester"))

         ;; Step 2: complete alpha -> beta becomes ready
         (cmd-complete temp-file "alpha" "tester")
         (define step2 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step2 "assign-beta-tester"))

         ;; Step 3: complete beta -> gamma becomes ready
         (cmd-complete temp-file "beta" "tester")
         (define step3 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step3 "assign-gamma-tester"))))))

   (test-suite
    "SPL assert command"

    (test-case "assert wraps content in claims"
      (with-temp-spl-plan
       (λ (temp-file)
         (cmd-assert temp-file "(given discovered-bug)" "tester" #:description "repro steps")
         (define content (file->string temp-file))
         (check-true (string-contains? content "(claims agent:tester"))
         (check-true (string-contains? content ":note \"repro steps\""))
         (check-true (string-contains? content "(given discovered-bug)"))))))))

;; =============================================================================
;; Describe Command Tests
;; =============================================================================

(define-runtime-path describe-test-plan "fixtures/describe-test.spl")

(define describe-tests
  (test-suite
   "Describe Command Tests"

   (test-suite
    "Basic describe functionality"

    (test-case "describe shows rule with meta"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-auth")))))
      (check-true (string-contains? output "Label: r-ready-auth"))
      (check-true (string-contains? output "(normally r-ready-auth"))
      (check-true (string-contains? output "description: Auth task becomes ready"))
      (check-true (string-contains? output "acceptance: Auth should be assignable")))

    (test-case "describe shows fact"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("task-auth")))))
      (check-true (string-contains? output "Fact: task-auth"))
      (check-true (string-contains? output "(given task-auth)")))

    (test-case "describe shows derived literal"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("ready-auth")))))
      (check-true (string-contains? output "Literal: ready-auth"))
      (check-true (string-contains? output "Derived by:"))
      (check-true (string-contains? output "r-ready-auth")))

    (test-case "describe shows rule without meta as (none)"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-assign-auth")))))
      (check-true (string-contains? output "Label: r-assign-auth"))
      (check-true (string-contains? output "Meta: (none)"))))

   (test-suite
    "Multiple labels"

    (test-case "describe accepts multiple labels"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-auth" "task-auth" "r-assign-auth")))))
      (check-true (string-contains? output "Label: r-ready-auth"))
      (check-true (string-contains? output "Fact: task-auth"))
      (check-true (string-contains? output "Label: r-assign-auth"))
      ;; Should have separators between entries
      (check-true (string-contains? output "---"))))

   (test-suite
    "JSON output"

    (test-case "describe JSON for single label"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-auth")
                                          #:format 'json))))
      (define parsed (string->jsexpr output))
      (check-true (hash? parsed))
      (check-equal? (hash-ref parsed 'label) "r-ready-auth")
      (check-equal? (hash-ref parsed 'type) "rule")
      (check-true (hash-has-key? parsed 'rules)))

    (test-case "describe JSON for multiple labels returns array"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-auth" "task-auth")
                                          #:format 'json))))
      (define parsed (string->jsexpr output))
      (check-true (list? parsed))
      (check-equal? (length parsed) 2))

    (test-case "describe JSON includes meta"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-api")
                                          #:format 'json))))
      (define parsed (string->jsexpr output))
      (define rules (hash-ref parsed 'rules))
      (define meta (hash-ref (first rules) 'meta))
      (check-equal? (hash-ref meta 'description) "API task depends on auth completion")
      (check-equal? (hash-ref meta 'source) "requirements.md")))

   (test-suite
    "SPL syntax"

    (test-case "describe uses SPL syntax for .spl files"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("r-ready-auth")))))
      ;; Should show SPL syntax, not DFL
      (check-true (string-contains? output "(normally r-ready-auth"))
      (check-false (string-contains? output "=>"))))

   (test-suite
    "Error handling"

    (test-case "describe shows not found for unknown label"
      (define output (capture-output
                      (λ () (cmd-describe (path->string describe-test-plan)
                                          '("nonexistent-label")))))
      (check-true (string-contains? output "not found"))))))

;; =============================================================================
;; Chain Cancellation Tests (Block/Unblock and Claim/Unclaim Cycles)
;; =============================================================================

(define chain-cancellation-tests
  (test-suite
   "Chain Cancellation Pattern Tests"

   (test-suite
    "Block/Unblock Cycles"

    (test-case "block v1 adds chain pattern rules"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (define output (capture-output (λ () (cmd-block temp-file "auth" "needs review" "dev"))))
         ;; Should use chain pattern: state rule + chain rule
         (check-true (string-contains? output "r-state-v1-auth"))
         (check-true (string-contains? output "state-blocked-v1-auth"))
         (check-true (string-contains? output "r-chain-v1-auth"))
         (check-true (string-contains? output "blocked-auth")))))

    (test-case "block v1 results in blocked-auth being concluded"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "needs review" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status "+d blocked-auth")))))

    (test-case "unblock v2 cancels block v1 state"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "needs review" "dev")
         (define output (capture-output (λ () (cmd-unblock temp-file "auth" "dev"))))
         ;; Should cancel v1's state
         (check-true (string-contains? output "r-cancel-v1-auth"))
         (check-true (string-contains? output "(not state-blocked-v1-auth)"))
         ;; Should have unblocked rule
         (check-true (string-contains? output "r-unblocked-v2-auth"))
         (check-true (string-contains? output "(not blocked-auth)")))))

    (test-case "unblock v2 results in blocked-auth being refuted"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "needs review" "dev")
         (cmd-unblock temp-file "auth" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         ;; blocked-auth should NOT be concluded (should be refuted)
         (check-false (string-contains? status "+d blocked-auth"))
         ;; ¬state-blocked-v1 should be concluded (negation of the state)
         (check-true (string-contains? status "¬state-blocked-v1-auth")))))

    (test-case "block v3 re-blocks after unblock v2"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "first block" "dev")
         (cmd-unblock temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-block temp-file "auth" "second block" "dev"))))
         ;; Should cancel v2's state
         (check-true (string-contains? output "r-cancel-v2-auth"))
         (check-true (string-contains? output "(not state-unblocked-v2-auth)"))
         ;; Should have new chain rule that beats v2's unblocked rule
         (check-true (string-contains? output "r-chain-v3-auth"))
         (check-true (string-contains? output "(prefer r-chain-v3-auth r-unblocked-v2-auth)")))))

    (test-case "block v3 results in blocked-auth being concluded again"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "first block" "dev")
         (cmd-unblock temp-file "auth" "dev")
         (cmd-block temp-file "auth" "second block" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         ;; blocked-auth should be concluded again
         (check-true (string-contains? status "+d blocked-auth")))))

    (test-case "full block/unblock/block/unblock cycle works"
      (with-chain-cancellation-plan
       (λ (temp-file)
         ;; v1: block
         (cmd-block temp-file "auth" "first block" "dev")
         (define status1 (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status1 "+d blocked-auth"))

         ;; v2: unblock
         (cmd-unblock temp-file "auth" "dev")
         (define status2 (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? status2 "+d blocked-auth"))

         ;; v3: block
         (cmd-block temp-file "auth" "second block" "dev")
         (define status3 (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status3 "+d blocked-auth"))

         ;; v4: unblock
         (cmd-unblock temp-file "auth" "dev")
         (define status4 (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? status4 "+d blocked-auth")))))

    (test-case "double block is rejected"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "first block" "dev")
         (define output (capture-output (λ () (cmd-block temp-file "auth" "second block" "dev"))))
         (check-true (string-contains? output "already blocked")))))

    (test-case "double block does not append new version"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "first block" "dev")
         (cmd-block temp-file "auth" "second block" "dev")
         (define content (file->string temp-file))
         (check-true (string-contains? content "block-v1-auth"))
         (check-false (string-contains? content "block-v2-auth")))))

    (test-case "double unblock is rejected"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-block temp-file "auth" "first block" "dev")
         (cmd-unblock temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-unblock temp-file "auth" "dev"))))
         (check-true (string-contains? output "already unblocked"))))))

   (test-suite
    "Claim/Unclaim Cycles"

    (test-case "claim v1 adds chain pattern rules"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (define output (capture-output (λ () (cmd-claim temp-file "auth" "dev"))))
         ;; Should use chain pattern: state rule + chain rule
         (check-true (string-contains? output "r-state-v1-auth"))
         (check-true (string-contains? output "state-claimed-v1-auth"))
         (check-true (string-contains? output "r-chain-v1-auth"))
         (check-true (string-contains? output "claimed-auth")))))

    (test-case "claim v1 results in claimed-auth being concluded"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status "+d claimed-auth")))))

    (test-case "unclaim v2 cancels claim v1 state"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-unclaim temp-file "auth" "dev"))))
         ;; Should cancel v1's state
         (check-true (string-contains? output "r-cancel-v1-auth"))
         (check-true (string-contains? output "(not state-claimed-v1-auth)"))
         ;; Should have unclaimed rule
         (check-true (string-contains? output "r-unclaimed-v2-auth"))
         (check-true (string-contains? output "(not claimed-auth)")))))

    (test-case "unclaim v2 results in claimed-auth being refuted"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (cmd-unclaim temp-file "auth" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         ;; claimed-auth should NOT be concluded (should be refuted)
         (check-false (string-contains? status "+d claimed-auth"))
         ;; ¬state-claimed-v1 should be concluded (negation of the state)
         (check-true (string-contains? status "¬state-claimed-v1-auth")))))

    (test-case "claim v3 re-claims after unclaim v2"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (cmd-unclaim temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-claim temp-file "auth" "dev"))))
         ;; Should cancel v2's state
         (check-true (string-contains? output "r-cancel-v2-auth"))
         (check-true (string-contains? output "(not state-unclaimed-v2-auth)"))
         ;; Should have new chain rule that beats v2's unclaimed rule
         (check-true (string-contains? output "r-chain-v3-auth"))
         (check-true (string-contains? output "(prefer r-chain-v3-auth r-unclaimed-v2-auth)")))))

    (test-case "claim v3 results in claimed-auth being concluded again"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (cmd-unclaim temp-file "auth" "dev")
         (cmd-claim temp-file "auth" "dev")
         (define status (capture-output (λ () (cmd-status temp-file))))
         ;; claimed-auth should be concluded again
         (check-true (string-contains? status "+d claimed-auth")))))

    (test-case "full claim/unclaim/claim/unclaim cycle works"
      (with-chain-cancellation-plan
       (λ (temp-file)
         ;; v1: claim
         (cmd-claim temp-file "auth" "dev")
         (define status1 (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status1 "+d claimed-auth"))

         ;; v2: unclaim
         (cmd-unclaim temp-file "auth" "dev")
         (define status2 (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? status2 "+d claimed-auth"))

         ;; v3: claim
         (cmd-claim temp-file "auth" "dev")
         (define status3 (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? status3 "+d claimed-auth"))

         ;; v4: unclaim
         (cmd-unclaim temp-file "auth" "dev")
         (define status4 (capture-output (λ () (cmd-status temp-file))))
         (check-false (string-contains? status4 "+d claimed-auth")))))

    (test-case "double claim is rejected"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-claim temp-file "auth" "dev"))))
         (check-true (string-contains? output "already claimed")))))

    (test-case "double unclaim is rejected"
      (with-chain-cancellation-plan
       (λ (temp-file)
         (cmd-claim temp-file "auth" "dev")
         (cmd-unclaim temp-file "auth" "dev")
         (define output (capture-output (λ () (cmd-unclaim temp-file "auth" "dev"))))
         (check-true (string-contains? output "already unclaimed"))))))))

;; =============================================================================
;; Run tests
;; =============================================================================

(module+ test
  (run-tests hence-tests)
  (run-tests mining-tests)
  (run-tests abductive-tests)
  (run-tests spl-lifecycle-tests)
  (run-tests describe-tests)
  (run-tests chain-cancellation-tests))

(module+ main
  (run-tests hence-tests)
  (run-tests chain-cancellation-tests))
