; SPDX-License-Identifier: AGPL-3.0-or-later
; Copyright (c) 2026 Anuna Research

#lang racket/base

(require rackunit
         rackunit/text-ui
         racket/file
         racket/port
         racket/string
         racket/runtime-path
         spindle
         "../main.rkt")

(define-runtime-path example-plan "../examples/api-project.dfl")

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
         (cmd-complete temp-file "models")

         ;; Now crud should be ready
         (define after (capture-output (λ () (cmd-status temp-file))))
         (check-true (string-contains? after "+d ready_crud"))
         (check-true (string-contains? after "+D completed_models")))))

    (test-case "block adds blocking fact"
      (with-temp-plan
       (λ (temp-file)
         (define output (capture-output (λ () (cmd-block temp-file "models" "waiting for review"))))
         (check-true (string-contains? output "blocked_models"))))))

   (test-suite
    "Explanations"

    (test-case "explain shows derivation for concluded literal"
      (define output (capture-output (λ () (cmd-explain (path->string example-plan) "ready_models"))))
      (check-true (string-contains? output "Defeasibly Provable"))
      (check-true (string-contains? output "DERIVATION"))
      (check-true (string-contains? output "r40")))

    (test-case "explain indicates when literal is not concluded"
      (define output (capture-output (λ () (cmd-explain (path->string example-plan) "ready_tests"))))
      (check-true (string-contains? output "NOT concluded")))

    (test-case "why-not shows missing prerequisites"
      (define output (capture-output (λ () (cmd-why-not (path->string example-plan) "ready_tests"))))
      (check-true (string-contains? output "not concluded"))
      (check-true (string-contains? output "completed_crud"))
      (check-true (string-contains? output "NOT concluded")))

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
         (cmd-complete temp-file "models")
         (define step2 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step2 "assignTo_crud_coder"))
         (check-false (string-contains? step2 "assignTo_tests_coder"))

         ;; Step 3: complete auth -> still need crud for tests
         (cmd-complete temp-file "auth")
         (define step3 (capture-output (λ () (cmd-next temp-file))))
         (check-false (string-contains? step3 "assignTo_tests_coder"))

         ;; Step 4: complete crud -> tests becomes ready
         (cmd-complete temp-file "crud")
         (define step4 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step4 "assignTo_tests_coder"))

         ;; Step 5: complete tests -> review becomes ready
         (cmd-complete temp-file "tests")
         (define step5 (capture-output (λ () (cmd-next temp-file))))
         (check-true (string-contains? step5 "assignTo_review_security"))))))))

;; =============================================================================
;; Run tests
;; =============================================================================

(module+ test
  (run-tests hence-tests))

(module+ main
  (run-tests hence-tests))
