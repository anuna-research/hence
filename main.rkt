#!/usr/bin/env racket
#lang racket/base

;;; hence - CLI for multi-agent LLM plan coordination using defeasible logic
;;;
;;; LLM agents generate plans in DFL format. This tool reasons about next steps,
;;; assignments, and completion. Multiple agents query the same plan and accumulate
;;; facts as work progresses.

(require racket/cmdline
         racket/string
         racket/format
         racket/match
         racket/list
         racket/set
         racket/file
         racket/port
         spindle)

;; Export command functions for testing
(provide cmd-status
         cmd-next
         cmd-assign
         cmd-complete
         cmd-block
         cmd-explain
         cmd-why-not
         cmd-trace
         cmd-validate)

;; ============================================================================
;; File parsing - load DFL from file (with import support)
;; ============================================================================

(define (parse-dfl-file path)
  "Load a DFL plan file and parse it (supports @import)"
  (unless (file-exists? path)
    (error 'parse-dfl-file "File not found: ~a" path))
  (parse-dfl-file-with-imports path))

(define (load-and-reason file)
  "Load a DFL plan file and run defeasible reasoning"
  (define theory (parse-dfl-file file))
  (define conclusions (reason theory))
  (values theory conclusions))

;; ============================================================================
;; Conclusion helpers
;; ============================================================================

(define (conclusion-definite? c)
  (memq (conclusion-conclusion-type c)
        (list CONCLUSION-DEFINITE-PROVABLE CONCLUSION-DEFINITE-NOT-PROVABLE)))

(define (conclusion-positive? c)
  (memq (conclusion-conclusion-type c)
        (list CONCLUSION-DEFINITE-PROVABLE CONCLUSION-DEFEASIBLE-PROVABLE)))

(define (partition-conclusions conclusions)
  "Separate definite (+D) from defeasible (+d) conclusions"
  (define definite '())
  (define defeasible '())
  (for ([c conclusions])
    (when (conclusion-positive? c)
      (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
          (set! definite (cons c definite))
          (set! defeasible (cons c defeasible)))))
  (values (reverse definite) (reverse defeasible)))

;; ============================================================================
;; Display helpers
;; ============================================================================

(define (display-conclusion c)
  (define prefix
    (match (conclusion-conclusion-type c)
      [(== CONCLUSION-DEFINITE-PROVABLE) "+D"]
      [(== CONCLUSION-DEFEASIBLE-PROVABLE) "+d"]
      [(== CONCLUSION-DEFINITE-NOT-PROVABLE) "-D"]
      [(== CONCLUSION-DEFEASIBLE-NOT-PROVABLE) "-d"]
      [_ "??"]))
  (printf "  ~a ~a~n" prefix (literal->string (conclusion-literal c))))

(define (display-conclusions conclusions)
  (define-values (definite defeasible) (partition-conclusions conclusions))
  (unless (null? definite)
    (displayln "Definite conclusions:")
    (for-each display-conclusion definite)
    (newline))
  (unless (null? defeasible)
    (displayln "Defeasible conclusions:")
    (for-each display-conclusion defeasible)))

;; ============================================================================
;; Plan-specific queries
;; ============================================================================

(define (literal-has-prefix? lit prefix)
  "Check if literal name starts with prefix (supports both assignTo_ and assignTo( formats)"
  (define name (literal-name lit))
  (or (string=? name prefix)
      (string-prefix? name (string-append prefix "("))
      (string-prefix? name (string-append prefix "_"))))

(define (extract-by-prefix conclusions prefix)
  "Extract conclusions with literal names starting with prefix"
  (filter (λ (c)
            (and (conclusion-positive? c)
                 (literal-has-prefix? (conclusion-literal c) prefix)))
          conclusions))

(define (extract-assignments conclusions)
  "Extract assignTo conclusions (both assignTo_task_agent and assignTo(task, agent) formats)"
  (extract-by-prefix conclusions "assignTo"))

(define (extract-ready-tasks conclusions)
  "Extract ready conclusions (both ready_task and ready(task) formats)"
  (extract-by-prefix conclusions "ready"))

(define (extract-blocked conclusions)
  "Extract blocked conclusions"
  (extract-by-prefix conclusions "blocked"))

(define (extract-task-from-ready ready-lit)
  "Extract task name from ready literal (ready_task or ready(task))"
  (define name (literal-name ready-lit))
  (cond
    [(string-prefix? name "ready_")
     (substring name 6)]  ; Remove "ready_" prefix
    [(regexp-match #rx"ready\\(([^)]+)\\)" name) => (λ (m) (second m))]
    [else name]))

(define (extract-task-from-assignment assign-lit)
  "Extract task name from assignment literal (assignTo_task_agent or assignTo(task, agent))"
  (define name (literal-name assign-lit))
  (cond
    [(string-prefix? name "assignTo_")
     ;; Format: assignTo_task_agent - extract task (first part after assignTo_)
     (define parts (string-split (substring name 9) "_"))
     (if (>= (length parts) 1) (first parts) name)]
    [(regexp-match #rx"assignTo\\(([^,]+)," name) => (λ (m) (second m))]
    [else name]))

(define (extract-next-actions conclusions)
  "Determine next actions from assignments and ready tasks"
  (define assignments (extract-assignments conclusions))
  (define ready (extract-ready-tasks conclusions))
  (define blocked (extract-blocked conclusions))

  ;; Get ready task names
  (define ready-tasks
    (for/list ([r ready])
      (extract-task-from-ready (conclusion-literal r))))

  ;; Get blocked task names
  (define blocked-tasks
    (for/list ([b blocked])
      (define name (literal-name (conclusion-literal b)))
      (cond
        [(string-prefix? name "blocked_") (substring name 8)]
        [(regexp-match #rx"blocked\\(([^)]+)\\)" name) => (λ (m) (second m))]
        [else name])))

  ;; Filter assignments: return those for ready tasks, exclude blocked
  (if (null? ready)
      assignments
      (filter (λ (a)
                (define task (extract-task-from-assignment (conclusion-literal a)))
                (and (member task ready-tasks)
                     (not (member task blocked-tasks))))
              assignments)))

;; ============================================================================
;; Commands
;; ============================================================================

(define (cmd-status file)
  "Show all conclusions"
  (define-values (theory conclusions) (load-and-reason file))
  (display-conclusions conclusions))

(define (cmd-next file)
  "Show next actions"
  (define-values (theory conclusions) (load-and-reason file))
  (display-conclusions conclusions)
  (newline)
  (displayln "Next actions:")
  (define next (extract-next-actions conclusions))
  (if (null? next)
      (displayln "  (no actions available)")
      (for ([a next] [i (in-naturals 1)])
        (printf "  ~a. ~a~n" i (literal->string (conclusion-literal a))))))

(define (cmd-assign file)
  "Show agent assignments"
  (define-values (theory conclusions) (load-and-reason file))
  (displayln "Agent assignments:")
  (define assignments (extract-assignments conclusions))
  (if (null? assignments)
      (displayln "  (no assignments)")
      (for-each display-conclusion assignments)))

(define (cmd-complete file task)
  "Add completion fact and re-reason"
  (define fact-id (format "f_completed_~a" task))
  (define new-fact (format "~n~a: >> completed_~a~n" fact-id task))
  (display-to-file new-fact file #:exists 'append)
  (printf "Added: ~a: >> completed_~a~n" fact-id task)
  (newline)
  (cmd-next file))

(define (cmd-block file task reason)
  "Add blocking fact and re-reason"
  (define fact-id (format "f_blocked_~a" task))
  (define new-fact (format "~n~a: >> blocked_~a  # ~a~n" fact-id task reason))
  (display-to-file new-fact file #:exists 'append)
  (printf "Added: ~a: >> blocked_~a~n" fact-id task)
  (newline)
  (cmd-next file))

(define (cmd-explain file literal-str)
  "Explain why a literal was concluded - shows derivation chain"
  (define-values (theory conclusions) (load-and-reason file))
  (define target (simple-literal literal-str))

  (displayln "═══════════════════════════════════════════════════════════════")
  (printf "Explanation: ~a~n" literal-str)
  (displayln "═══════════════════════════════════════════════════════════════")
  (newline)

  ;; Check if the literal is concluded
  (define found
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (if found
      (let ([rules-for-lit (theory-rules-for-literal theory target)])
        (printf "Status: ~a~n"
                (if (eq? (conclusion-conclusion-type found) CONCLUSION-DEFINITE-PROVABLE)
                    "Definitely provable (+D)"
                    "Defeasibly provable (+d)"))
        (newline)
        (displayln "Derivation:")
        (for ([rule rules-for-lit])
          (let ([body-ok?
                 (andmap (λ (lit)
                           (let ([lit-str (literal->string lit)])
                             (findf (λ (c)
                                      (and (conclusion-positive? c)
                                           (equal? (literal->string (conclusion-literal c)) lit-str)))
                                    conclusions)))
                         (rule-body rule))])
            (when body-ok?
              (printf "  Via rule ~a: ~a~n" (rule-label rule) (rule->string rule))
              (unless (null? (rule-body rule))
                (displayln "  Prerequisites:")
                (for ([lit (rule-body rule)])
                  (printf "    ✓ ~a~n" (literal->string lit))))))))
      (printf "~a is NOT concluded. Use 'hence why-not' to see why.~n" literal-str)))

(define (cmd-why-not file literal-str)
  "Explain why a literal was NOT concluded"
  (define-values (theory conclusions) (load-and-reason file))
  (define target (simple-literal literal-str))

  (displayln "═══════════════════════════════════════════════════════════════")
  (printf "Why not: ~a~n" literal-str)
  (displayln "═══════════════════════════════════════════════════════════════")
  (newline)

  ;; Check if it's actually concluded
  (define found
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (if found
      (printf "Actually, ~a IS concluded (~a).~n"
              literal-str
              (if (eq? (conclusion-conclusion-type found) CONCLUSION-DEFINITE-PROVABLE) "+D" "+d"))
      (let ([rules-for-lit (theory-rules-for-literal theory target)])
        (displayln "This literal is not concluded. Checking rules that could derive it...")
        (newline)
        (if (null? rules-for-lit)
            (begin
              (printf "No rules can conclude ~a.~n" literal-str)
              (displayln "This would need to be asserted as a fact."))
            (for ([rule rules-for-lit])
              (printf "Rule ~a could derive it: ~a~n"
                      (rule-label rule)
                      (rule->string rule))
              (displayln "  Body literals needed:")
              (for ([lit (rule-body rule)])
                (let* ([lit-str (literal->string lit)]
                       [concluded?
                        (findf (λ (c)
                                 (and (conclusion-positive? c)
                                      (equal? (literal->string (conclusion-literal c)) lit-str)))
                               conclusions)])
                  (if concluded?
                      (printf "    ✓ ~a (concluded)~n" lit-str)
                      (printf "    ✗ ~a (NOT concluded)~n" lit-str))))
              (newline))))))

(define (cmd-trace file)
  "Show full reasoning trace with all derivations"
  (define-values (theory conclusions) (load-and-reason file))

  (displayln "═══════════════════════════════════════════════════════════════")
  (displayln "Full Reasoning Trace")
  (displayln "═══════════════════════════════════════════════════════════════")
  (newline)

  ;; Show facts
  (displayln "Facts:")
  (for ([f (theory-all-rules theory)]
        #:when (eq? (rule-rule-type f) RULE-TYPE-FACT))
    (printf "  ~a~n" (rule->string f)))
  (newline)

  ;; Show rules
  (displayln "Rules:")
  (for ([r (theory-all-rules theory)]
        #:when (not (eq? (rule-rule-type r) RULE-TYPE-FACT)))
    (printf "  ~a~n" (rule->string r)))
  (newline)

  ;; Show superiorities
  (define sups (theory-superiorities theory))
  (unless (null? sups)
    (displayln "Superiorities:")
    (for ([s sups])
      (printf "  ~a~n" (superiority->string s)))
    (newline))

  ;; Show conclusions
  (displayln "Conclusions:")
  (for ([c conclusions]
        #:when (conclusion-positive? c))
    (define prefix
      (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
          "+D" "+d"))
    (define lit-str (literal->string (conclusion-literal c)))
    (printf "  ~a ~a~n" prefix lit-str))
  (newline))

(define (cmd-validate file)
  "Validate plan syntax"
  (with-handlers ([exn:fail? (λ (e)
                               (printf "Invalid: ~a~n" (exn-message e))
                               (exit 1))])
    (parse-dfl-file file)
    (displayln "Valid DFL plan.")))

;; ============================================================================
;; Main
;; ============================================================================

(define (show-help)
  (displayln "hence - Multi-agent LLM plan coordination using defeasible logic")
  (newline)
  (displayln "Usage: hence <command> <file> [args...]")
  (newline)
  (displayln "Commands:")
  (displayln "  next <file>                  Show next actions")
  (displayln "  status <file>                Show all conclusions")
  (displayln "  assign <file>                Show agent assignments")
  (displayln "  complete <file> <task>       Mark task complete")
  (displayln "  block <file> <task> <reason> Mark task blocked")
  (displayln "  validate <file>              Check plan syntax")
  (newline)
  (displayln "Explanation commands:")
  (displayln "  explain <file> <literal>     Why was this concluded?")
  (displayln "  why-not <file> <literal>     Why was this NOT concluded?")
  (displayln "  trace <file>                 Full reasoning trace")
  (newline)
  (displayln "Examples:")
  (displayln "  hence next project.dfl")
  (displayln "  hence explain project.dfl \"assignTo(auth, security)\"")
  (displayln "  hence why-not project.dfl \"ready(tests)\"")
  (displayln "  hence complete project.dfl models"))

(define (main args)
  (match args
    [(list) (show-help)]
    [(list "help") (show-help)]
    [(list "--help") (show-help)]
    [(list "-h") (show-help)]
    [(list "next" file) (cmd-next file)]
    [(list "status" file) (cmd-status file)]
    [(list "assign" file) (cmd-assign file)]
    [(list "complete" file task) (cmd-complete file task)]
    [(list "block" file task reason) (cmd-block file task reason)]
    [(list "explain" file literal) (cmd-explain file literal)]
    [(list "why-not" file literal) (cmd-why-not file literal)]
    [(list "trace" file) (cmd-trace file)]
    [(list "validate" file) (cmd-validate file)]
    [_ (displayln "Unknown command. Use 'hence help' for usage.")
       (exit 1)]))

(module+ main
  (main (vector->list (current-command-line-arguments))))
