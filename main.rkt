#!/usr/bin/env racket
; SPDX-License-Identifier: AGPL-3.0-or-later
; Copyright (c) 2026 Anuna Research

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
         racket/path
         racket/date
         racket/hash
         json
         ;; Core spindle modules
         spindle
         spindle/mining
         ;; New modular imports from spindle-racket (via src/ paths)
         (prefix-in unified: spindle/src/unified)         ; Auto-detect DFL/SPL format
         (prefix-in lang: spindle/src/lang/main)          ; SPL (Spindle Lisp) parser
         (prefix-in query: spindle/src/query/query)       ; Core query operations
         (prefix-in qexplain: spindle/src/query/explain)  ; Explanation module
         (prefix-in qwhy-not: spindle/src/query/why-not)  ; Why-not analysis
         (prefix-in qabduction: spindle/src/query/abduction)  ; Abduction
         (prefix-in qvalidate: spindle/src/query/validate)    ; Validation
         (prefix-in qstructs: spindle/src/query/structs)      ; Query structs
         (prefix-in trust: spindle/src/trust/reason)      ; Trust-weighted reasoning
         (prefix-in tsource: spindle/src/trust/source)    ; Source identity
         (prefix-in tstructs: spindle/src/trust/structs)  ; Trust structs
         (prefix-in temporal: spindle/src/temporal)       ; Allen interval algebra
         (prefix-in repl: spindle/src/query/repl))        ; Interactive REPL

;; Version (synced by release.sh from info.rkt)
(define hence-version "0.5.1")

;; Get git describe version, falling back to hence-version
(define (get-git-version)
  (with-handlers ([exn:fail? (lambda (_) hence-version)])
    (define-values (proc stdout stdin stderr)
      (subprocess #f #f #f (find-executable-path "git") "describe" "--tags" "--always"))
    (subprocess-wait proc)
    (if (zero? (subprocess-status proc))
        (string-trim (port->string stdout))
        hence-version)))

;; Display full version information
(define (show-version)
  (displayln (format "hence ~a" (get-git-version)))
  (displayln "CLI for multi-agent LLM coordination using defeasible logic")
  (displayln "Copyright (c) 2026 Anuna Research")
  (displayln "License: AGPL-3.0-or-later")
  (displayln "https://codeberg.org/anuna/hence"))

;; Export command functions for testing
(provide cmd-status
         cmd-next
         cmd-assign
         cmd-complete
         cmd-block
         cmd-unblock
         cmd-claim
         cmd-unclaim
         cmd-assert
         cmd-assert-json
         cmd-explain
         cmd-why-not
         cmd-describe
         cmd-require
         cmd-require-json
         cmd-what-if
         cmd-trace
         cmd-validate
         cmd-llm
         cmd-next-json
         cmd-status-json
         cmd-assign-json
         cmd-next-agent-json
         cmd-assign-agent-json
         cmd-board
         cmd-board-verbose
         cmd-board-json
         cmd-board-agent
         cmd-board-agent-json
         ;; Identity and setup commands
         cmd-whoami
         cmd-info
         cmd-init
         cmd-board-tree
         display-plan-header
         build-ast-meta-cache
         hence-agent-default
         ;; Process mining commands (REQ-001)
         cmd-extract-log
         cmd-learn
         cmd-validate-rules
         abstract-predicate
         dfl-files-to-event-log)

;; ============================================================================
;; File parsing - load DFL from file (with import support)
;; ============================================================================

;; Detect file format from extension
(define (detect-format path)
  "Detect file format from extension (.dfl or .spl)"
  (define ext (path-get-extension (if (path? path) path (string->path path))))
  (cond
    [(not ext) 'dfl]  ; Default to DFL
    [(member ext '(#".dfl" #".DFL")) 'dfl]
    [(member ext '(#".spl" #".SPL")) 'spl]
    [else 'dfl]))  ; Default to DFL for unknown extensions

;; Format-aware naming helpers for lifecycle commands
;; SPL uses kebab-case (task-auth), DFL uses snake_case (task_auth)
(define (format-separator fmt)
  "Get the separator character for the given format"
  (if (eq? fmt 'spl) "-" "_"))

(define (format-literal prefix task fmt)
  "Format a literal with appropriate separator for the file format"
  (format "~a~a~a" prefix (format-separator fmt) task))

(define (strip-task-prefix task-raw fmt)
  "Strip task prefix (task_ or task-) if present, based on format"
  (define sep (format-separator fmt))
  (define prefix (string-append "task" sep))
  (if (string-prefix? task-raw prefix)
      (substring task-raw (string-length prefix))
      ;; Also handle the other format's prefix for user convenience
      (let ([other-prefix (if (eq? fmt 'spl) "task_" "task-")])
        (if (string-prefix? task-raw other-prefix)
            (substring task-raw (string-length other-prefix))
            task-raw))))

(define (parse-dfl-file path)
  "Load a DFL or SPL plan file and parse it (supports @import, auto-detects format)"
  (unless (file-exists? path)
    (displayln (format "Error: File not found: ~a" path))
    (exit 1))
  (define fmt (detect-format path))
  (with-handlers ([exn:fail? (λ (e)
                               (define msg (exn-message e))
                               (cond
                                 [(string-contains? msg "unexpected EOF")
                                  (displayln (format "Error: File is empty or incomplete: ~a" path))]
                                 [(string-contains? msg "Parse error")
                                  (displayln (format "Error: Invalid ~a syntax in ~a"
                                                     (if (eq? fmt 'spl) "SPL" "DFL") path))
                                  (displayln msg)]
                                 [else
                                  (displayln (format "Error: Failed to parse ~a" path))
                                  (displayln msg)])
                               (exit 1))])
    (case fmt
      [(spl)
       ;; Use SPL parser for .spl files
       (define-values (ast errors) (lang:parse-spl-file path))
       (if (null? errors)
           ;; Ground the theory to support first-order variables
           (lang:ground-theory (lang:spl-ast-to-theory ast))
           (error 'parse-dfl-file "SPL parse errors: ~a" errors))]
      [else
       ;; Use DFL parser for .dfl files (with import support)
       (parse-dfl-file-with-imports path)])))

;; ============================================================================
;; Hence.run Integration (REQ-004) - URL Detection (early definitions)
;; ============================================================================

(define hence-run-base-url "https://hence.run")

(define (hence-run-url? str)
  "Check if string is a hence.run URL"
  (and (string? str)
       (or (string-prefix? str "https://hence.run/")
           (string-prefix? str "http://hence.run/"))))

(define (extract-token-from-url url)
  "Extract the capability token from a hence.run URL like https://hence.run/p/{token}"
  (define match (regexp-match #rx"hence\\.run/p/([A-Za-z0-9_-]+)" url))
  (and match (second match)))

;; Forward declaration - will be defined after HTTP client
;; Returns (values theory format) for remote URLs
(define load-remote-plan #f)

(define (load-and-reason file-or-url)
  "Load a DFL plan file or remote URL and run defeasible reasoning.
   Returns (values theory conclusions format)."
  (define-values (theory fmt)
    (if (hence-run-url? file-or-url)
        (load-remote-plan file-or-url)
        (values (parse-dfl-file file-or-url) (detect-format file-or-url))))
  (define conclusions (reason theory))
  (values theory conclusions fmt))

;; ============================================================================
;; Hence.run Integration (REQ-004) - Config and Infrastructure
;; ============================================================================

(define (plan-path-or-url? str)
  "Determine if argument is a URL or local file path. Returns 'url or 'file"
  (if (hence-run-url? str) 'url 'file))

;; --- Config Directory ---

(define hence-config-dir
  (build-path (find-system-path 'home-dir) ".config" "hence"))

(define hence-plans-file
  (build-path hence-config-dir "plans.json"))

(define hence-identity-file
  (build-path hence-config-dir "identity.json"))

(define hence-agent-default (getenv "HENCE_AGENT"))

(define (ensure-config-directory!)
  "Create ~/.config/hence/ directory if it doesn't exist"
  (unless (directory-exists? hence-config-dir)
    (make-directory* hence-config-dir))
  hence-config-dir)

(define (load-plans-json)
  "Load plans.json or return empty hash if not exists"
  (with-handlers ([exn:fail? (lambda (_) (hasheq))])
    (if (file-exists? hence-plans-file)
        (call-with-input-file hence-plans-file read-json)
        (hasheq))))

(define (save-plans-json! plans)
  "Save plans hash to plans.json"
  (ensure-config-directory!)
  (call-with-output-file hence-plans-file
    (lambda (out) (write-json plans out))
    #:exists 'replace))

(define (store-plan-capabilities! plan-id caps)
  "Store capabilities for a plan in plans.json
   caps is a hash with 'admin, 'append, 'read tokens and 'created timestamp"
  (define plans (load-plans-json))
  (define updated (hash-set plans (string->symbol plan-id) caps))
  (save-plans-json! updated))

(define (get-plan-capabilities plan-id)
  "Get stored capabilities for a plan, or #f if not found"
  (define plans (load-plans-json))
  (hash-ref plans (string->symbol plan-id) #f))

(define (remove-plan-capabilities! plan-id)
  "Remove a plan from stored capabilities"
  (define plans (load-plans-json))
  (define updated (hash-remove plans (string->symbol plan-id)))
  (save-plans-json! updated))

(define (list-stored-plans)
  "List all stored plans with their capabilities"
  (hash->list (load-plans-json)))

;; --- Identity Management (Ed25519) ---

(require crypto
         crypto/libcrypto
         net/base64)

;; Base64url encoding/decoding (RFC 4648)
(define (bytes->base64url bs)
  "Encode bytes as base64url (URL-safe, no padding)"
  (define b64 (bytes->string/utf-8 (base64-encode bs #"")))
  (string-replace (string-replace b64 "+" "-") "/" "_"))

(define (base64url->bytes str)
  "Decode base64url string to bytes"
  (define b64 (string-replace (string-replace str "-" "+") "_" "/"))
  ;; Add padding if needed
  (define padded (string-append b64 (make-string (modulo (- 4 (modulo (string-length b64) 4)) 4) #\=)))
  (base64-decode (string->bytes/utf-8 padded)))

;; Get Ed25519 implementation from libcrypto
(define (get-ed25519-impl)
  (get-pk 'eddsa (list libcrypto-factory)))

(define (generate-ed25519-keypair)
  "Generate a new Ed25519 keypair. Returns private-key object."
  (generate-private-key (get-ed25519-impl) '((curve ed25519))))

;; Extract raw 32-byte public key from SubjectPublicKeyInfo DER format
;; Ed25519 SPKI is: 30 2a 30 05 06 03 2b 65 70 03 21 00 <32 bytes>
(define (extract-raw-public-key spki-der)
  "Extract raw 32-byte Ed25519 public key from SubjectPublicKeyInfo DER"
  (if (= (bytes-length spki-der) 44)
      (subbytes spki-der 12 44)  ; Skip 12-byte header
      (error 'extract-raw-public-key "Invalid SPKI length: ~a" (bytes-length spki-der))))

(define (load-or-create-identity!)
  "Load identity from identity.json or create new one.
   Returns private-key object (can derive public key from it)."
  (ensure-config-directory!)
  (if (file-exists? hence-identity-file)
      ;; Load existing from DER format
      (let* ([data (call-with-input-file hence-identity-file read-json)]
             [priv-der (base64url->bytes (hash-ref data 'privateKey))])
        (datum->pk-key priv-der 'PrivateKeyInfo (list libcrypto-factory)))
      ;; Generate new
      (let* ([priv-key (generate-ed25519-keypair)]
             [priv-der (pk-key->datum priv-key 'PrivateKeyInfo)]
             [pub-key (pk-key->public-only-key priv-key)]
             [pub-der (pk-key->datum pub-key 'SubjectPublicKeyInfo)]
             [pub-raw (extract-raw-public-key pub-der)])
        (call-with-output-file hence-identity-file
          (lambda (out)
            (write-json (hasheq 'privateKey (bytes->base64url priv-der)
                                'publicKey (bytes->base64url pub-raw))  ; Store raw key
                        out))
          #:exists 'replace)
        (printf "Generated new identity: ~a~n" (substring (bytes->base64url pub-raw) 0 8))
        priv-key)))

(define (sign-message priv-key message-bytes)
  "Sign a message with Ed25519 private key. Returns signature bytes."
  (pk-sign priv-key message-bytes))

(define (get-public-key-bytes priv-key)
  "Get raw 32-byte public key from private key"
  (define spki-der (pk-key->datum (pk-key->public-only-key priv-key) 'SubjectPublicKeyInfo))
  (extract-raw-public-key spki-der))

(define (get-public-key-id priv-key)
  "Get short identifier for public key"
  (define pub-bytes (get-public-key-bytes priv-key))
  (string-append "ed25519:" (substring (bytes->base64url pub-bytes) 0 8)))

;; Canonicalize JSON for signing (sorted keys)
(define (canonicalize-json obj)
  "Canonicalize a hash for signing - sorted keys, no extra whitespace"
  (cond
    [(hash? obj)
     (define sorted-keys (sort (hash-keys obj) symbol<?))
     (string-append "{"
                    (string-join
                     (for/list ([k sorted-keys])
                       (format "~s:~a" (symbol->string k) (canonicalize-json (hash-ref obj k))))
                     ",")
                    "}")]
    [(list? obj)
     (string-append "["
                    (string-join (map canonicalize-json obj) ",")
                    "]")]
    [(string? obj) (format "~s" obj)]
    [(number? obj) (format "~a" obj)]
    [(boolean? obj) (if obj "true" "false")]
    [(eq? obj 'null) "null"]
    [else (format "~s" obj)]))

;; --- HTTP Client ---
;; Using curl as subprocess because Cloudflare Workers has compatibility issues
;; with Racket's native HTTP client (TLS/SNI related)

(require racket/system
         racket/port)

;; Make HTTPS request using curl. Returns (values status-code json-body)
(define (https-request method host path #:headers [headers '()] #:body [body #f])
  "Make HTTPS request via curl. Returns (values status-code json-body)"
  (define url (format "https://~a~a" host path))
  (define curl-args
    (append
     (list "curl" "-s" "-w" "\n%{http_code}" "-X" method)
     (list "-H" "Accept: application/json")
     (if body
         (list "-H" "Content-Type: application/json" "-d" body)
         '())
     (list url)))

  (define-values (proc stdout stdin stderr)
    (apply subprocess #f #f #f (find-executable-path "curl") (cdr curl-args)))

  (close-output-port stdin)
  (define output (port->string stdout))
  (define err-output (port->string stderr))
  (close-input-port stdout)
  (close-input-port stderr)
  (subprocess-wait proc)

  ;; Parse output: body followed by newline and status code
  (define lines (string-split output "\n"))
  (define status-code
    (if (null? lines)
        500
        (or (string->number (last lines)) 500)))
  (define body-str
    (if (<= (length lines) 1)
        ""
        (string-join (take lines (- (length lines) 1)) "\n")))

  (define json-body
    (with-handlers ([exn:fail? (lambda (e) (hasheq 'error (exn-message e)))])
      (if (string=? body-str "")
          (hasheq)
          (read-json (open-input-string body-str)))))

  (values status-code json-body))

(define (hence-run-get endpoint token)
  "GET request to hence.run API. Returns parsed JSON or raises error."
  (define path (format "/p/~a~a" token endpoint))
  (define-values (status body) (https-request "GET" "hence.run" path))
  (cond
    [(= status 200) body]
    [(= status 403) (error 'hence-run-get "Forbidden: Token invalid, expired, or insufficient scope")]
    [(= status 404) (error 'hence-run-get "Plan not found")]
    [(= status 410) (error 'hence-run-get "Plan has been archived")]
    [(= status 429) (error 'hence-run-get "Rate limited. Try again later.")]
    [else (error 'hence-run-get "HTTP ~a: ~a" status body)]))

(define (hence-run-post endpoint token payload)
  "POST request to hence.run API. Returns parsed JSON or raises error."
  (define path (format "/p/~a~a" token endpoint))
  (define-values (status body)
    (https-request "POST" "hence.run" path #:body (jsexpr->string payload)))
  (cond
    [(or (= status 200) (= status 201)) body]
    [(= status 400)
     (define code (hash-ref body 'code "INVALID_PAYLOAD"))
     (error 'hence-run-post "Bad request (~a): ~a" code (hash-ref body 'message ""))]
    [(= status 401) (error 'hence-run-post "Invalid signature")]
    [(= status 403) (error 'hence-run-post "This URL doesn't have append permission")]
    [(= status 404) (error 'hence-run-post "Plan not found")]
    [(= status 410) (error 'hence-run-post "Plan has been archived")]
    [(= status 429) (error 'hence-run-post "Rate limited. Try again later.")]
    [else (error 'hence-run-post "HTTP ~a: ~a" status body)]))

(define (hence-run-create #:initial-forms [forms '()])
  "Create a new plan on hence.run. Returns response with capabilities."
  (define payload (if (null? forms)
                      (hasheq)
                      (hasheq 'forms forms)))
  (define-values (status body)
    (https-request "POST" "hence.run" "/create" #:body (jsexpr->string payload)))
  (cond
    [(or (= status 200) (= status 201)) body]
    [(= status 429) (error 'hence-run-create "Rate limited. Try again later.")]
    [else (error 'hence-run-create "HTTP ~a: ~a" status body)]))

(define (fetch-remote-log token)
  "Fetch log entries from a remote plan. Returns list of form strings."
  (define resp (hence-run-get "/log" token))
  (define entries (hash-ref resp 'entries '()))
  ;; Flatten all forms from all entries
  (apply append (map (lambda (e) (hash-ref e 'forms '())) entries)))

(define (append-to-remote token forms priv-key)
  "Append forms to a remote plan with Ed25519 signature."
  (define payload (hasheq 'forms forms 'type "append"))  ; Sorted: forms < type
  ;; Sign the canonicalized JSON (sorted keys, no whitespace)
  (define canonical-json (canonicalize-json payload))
  (define sig (sign-message priv-key (string->bytes/utf-8 canonical-json)))
  (define pub-bytes (get-public-key-bytes priv-key))
  (hence-run-post "/append" token
                  (hasheq 'payload payload
                          'sig (bytes->base64url sig)
                          'pubkey (bytes->base64url pub-bytes))))

;; --- Remote Plan Operations ---

;; Set the forward-declared load-remote-plan function
(set! load-remote-plan
      (lambda (url)
        "Load a plan from hence.run URL. Returns (values theory format).
         Remote plans always use SPL format."
        (define token (extract-token-from-url url))
        (unless token
          (error 'load-remote-plan "Invalid hence.run URL: ~a" url))
        (define forms (fetch-remote-log token))
        ;; Parse forms as SPL and build theory
        (define combined-spl (string-join forms "\n"))
        (define-values (ast errors) (lang:parse-spl-string combined-spl))
        (if (null? errors)
            (values (lang:ground-theory (lang:spl-ast-to-theory ast)) 'spl)
            (error 'load-remote-plan "Parse errors in remote plan: ~a" errors))))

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
;; Annotation helpers - wrappers around spindle's annotation functions
;; ============================================================================

(define (safe-get-annotations rule)
  "Get annotations from a rule using spindle's conversion"
  (get-rule-annotations rule))

(define (safe-annotations-empty? annots)
  "Check if annotations are empty"
  (annotations-empty? annots))

(define (safe-annotations-description annots)
  "Get description from annotations"
  (annotations-description annots))

(define (safe-annotations-source annots)
  "Get source from annotations"
  (annotations-source annots))

(define (safe-annotations-confidence annots)
  "Get confidence from annotations"
  (annotations-confidence annots))

(define (safe-annotations-justification annots)
  "Get justification from annotations"
  (annotations-justification annots))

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
  "Check if literal name starts with prefix (supports snake_case, camelCase, and kebab-case)"
  (define name (literal-name lit))
  (or (string=? name prefix)
      (string-prefix? name (string-append prefix "("))
      (string-prefix? name (string-append prefix "_"))
      (string-prefix? name (string-append prefix "-"))))

(define (extract-by-prefix conclusions prefix)
  "Extract conclusions with literal names starting with prefix"
  (filter (λ (c)
            (and (conclusion-positive? c)
                 (literal-has-prefix? (conclusion-literal c) prefix)))
          conclusions))

(define (extract-assignments conclusions)
  "Extract assignment conclusions (supports assignTo_, assignTo(, assign_, and assign- formats)"
  (append (extract-by-prefix conclusions "assignTo")
          (extract-by-prefix conclusions "assign")))

(define (extract-completed-tasks conclusions)
  "Extract list of completed task names from conclusions (handles completed_ and completed-)"
  (for/list ([c conclusions]
             #:when (and (conclusion-positive? c)
                         (let ([name (literal->string (conclusion-literal c))])
                           (or (string-prefix? name "completed_")
                               (string-prefix? name "completed-")))))
    (substring (literal->string (conclusion-literal c)) 10)))  ; Remove "completed_" or "completed-" prefix (both 10 chars)

(define (filter-assignments-for-completed assignments conclusions)
  "Filter out assignments for completed tasks"
  (define completed-tasks (extract-completed-tasks conclusions))
  (filter (λ (a)
            (define task (extract-task-from-assignment (conclusion-literal a)))
            (not (member task completed-tasks)))
          assignments))

(define (extract-ready-tasks conclusions)
  "Extract ready conclusions (both ready_task and ready(task) formats)"
  (extract-by-prefix conclusions "ready"))

(define (extract-blocked conclusions)
  "Extract blocked conclusions"
  (extract-by-prefix conclusions "blocked"))

(define (extract-all-tasks conclusions)
  "Extract all task names from task_X or task-X facts (deduplicated)"
  (remove-duplicates
   (for/list ([c conclusions]
              #:when (and (conclusion-positive? c)
                          (let ([name (literal->string (conclusion-literal c))])
                            (or (string-prefix? name "task_")
                                (string-prefix? name "task-")))))
     (substring (literal->string (conclusion-literal c)) 5))))  ; Remove "task_" or "task-" prefix (both 5 chars)

(define (extract-claimed-tasks conclusions)
  "Extract list of claimed task names from conclusions (handles claimed_ and claimed-)"
  (for/list ([c conclusions]
             #:when (and (conclusion-positive? c)
                         (let ([name (literal->string (conclusion-literal c))])
                           (or (string-prefix? name "claimed_")
                               (string-prefix? name "claimed-")))))
    (substring (literal->string (conclusion-literal c)) 8)))  ; Remove "claimed_" or "claimed-" prefix (both 8 chars)

(define (extract-blocked-tasks conclusions)
  "Extract list of blocked task names from conclusions (handles blocked_ and blocked-)"
  (for/list ([c conclusions]
             #:when (and (conclusion-positive? c)
                         (let ([name (literal->string (conclusion-literal c))])
                           (or (string-prefix? name "blocked_")
                               (string-prefix? name "blocked-")))))
    (substring (literal->string (conclusion-literal c)) 8)))  ; Remove "blocked_" or "blocked-" prefix (both 8 chars)

(define (extract-task-from-ready ready-lit)
  "Extract task name from ready literal (ready_task, ready-task, or ready(task))"
  (define name (literal-name ready-lit))
  (cond
    [(string-prefix? name "ready_")
     (substring name 6)]  ; Remove "ready_" prefix (DFL)
    [(string-prefix? name "ready-")
     (substring name 6)]  ; Remove "ready-" prefix (SPL)
    [(regexp-match #rx"ready\\(([^)]+)\\)" name) => (λ (m) (second m))]
    [else name]))

(define (extract-task-from-assignment assign-lit)
  "Extract task name from assignment literal (assignTo_task_agent, assign-to-task-agent, assign-task-agent, or assignTo(task, agent))"
  (define name (literal-name assign-lit))
  (cond
    [(string-prefix? name "assignTo_")
     ;; Format: assignTo_task_agent (DFL) - extract task (all parts except the last, which is agent)
     (define parts (string-split (substring name 9) "_"))
     (if (>= (length parts) 2)
         (string-join (drop-right parts 1) "_")  ; Join all but last part
         (if (>= (length parts) 1) (first parts) name))]
    [(string-prefix? name "assign-to-")
     ;; Format: assign-to-task-agent (SPL with "to") - strip "assign-to-" (10 chars), drop last part (agent)
     (define parts (string-split (substring name 10) "-"))
     (if (>= (length parts) 2)
         (string-join (drop-right parts 1) "-")
         (if (>= (length parts) 1) (first parts) name))]
    [(string-prefix? name "assign-")
     ;; Format: assign-task-agent (SPL without "to") - strip "assign-" (7 chars), drop last part (agent)
     (define parts (string-split (substring name 7) "-"))
     (if (>= (length parts) 2)
         (string-join (drop-right parts 1) "-")  ; Join all but last part
         (if (>= (length parts) 1) (first parts) name))]
    [(regexp-match #rx"assignTo\\(([^,]+)," name) => (λ (m) (second m))]
    [else name]))

(define (filter-conflicting-assignments assignments)
  "Remove inferior assignments when multiple agents are assigned to the same task.
   Keeps security agent over coder when both exist for same task.
   NOTE: This is a fallback heuristic used by extract-next-actions."
  (define by-task (make-hash))
  ;; Group assignments by task
  (for ([a assignments])
    (define task (extract-task-from-assignment (conclusion-literal a)))
    (hash-update! by-task task (λ (lst) (cons a lst)) '()))
  ;; For each task, if multiple assignments, prefer security > coder > others
  (for/fold ([result '()])
            ([(task assigns) (in-hash by-task)])
    (define chosen
      (cond
        [(= 1 (length assigns)) (first assigns)]
        [else
         ;; Multiple assignments - prefer security agent
         (define names (map (λ (a) (literal->string (conclusion-literal a))) assigns))
         (or (findf (λ (a) (string-contains? (literal->string (conclusion-literal a)) "_security")) assigns)
             (first assigns))]))
    (cons chosen result)))

(define (parse-superiorities-to-hash sups)
  "Parse superiority relations into a hash: inferior-label -> list of superior-labels"
  (define sup-hash (make-hash))
  (for ([s sups])
    (define str (superiority->string s))
    (define parts (string-split str " > "))
    (when (= (length parts) 2)
      (define superior (first parts))
      (define inferior (second parts))
      (hash-update! sup-hash inferior (λ (lst) (cons superior lst)) '())))
  sup-hash)

(define (check-superiority-defeat theory conclusions literal-str)
  "Check if an assignment is superseded by another assignment via superiority.
   Returns a list of (winning-assignment winning-rule this-rule) tuples if defeated, or '() if not."
  ;; Only check assignments
  (if (not (string-prefix? literal-str "assignTo_"))
      '()
      (let* ([target (simple-literal literal-str)]
             [task (extract-task-from-assignment target)]
             ;; Get all concluded assignments for this task
             [all-assignments
              (filter (λ (c)
                        (and (conclusion-positive? c)
                             (string-prefix? (literal->string (conclusion-literal c)) "assignTo_")
                             (equal? (extract-task-from-assignment (conclusion-literal c)) task)))
                      conclusions)])
        ;; If only one assignment for this task, no superiority conflict
        (if (<= (length all-assignments) 1)
            '()
            (let ([rules-for-lit (theory-rules-for-literal theory target)])
              (if (null? rules-for-lit)
                  '()
                  (let* ([this-rule-label (rule-label (first rules-for-lit))]
                         ;; Get superiority relations
                         [sups (theory-superiorities theory)]
                         [sup-hash (parse-superiorities-to-hash sups)]
                         [superiors (hash-ref sup-hash this-rule-label '())])
                    ;; Check if any other assignment's rule is superior to this one
                    (filter
                     values
                     (for/list ([other all-assignments]
                                #:when (not (equal? (literal->string (conclusion-literal other)) literal-str)))
                       (let* ([other-rules (theory-rules-for-literal theory (conclusion-literal other))]
                              [other-rule-label (if (null? other-rules) #f (rule-label (first other-rules)))])
                         (if (and other-rule-label (member other-rule-label superiors))
                             (list (literal->string (conclusion-literal other)) other-rule-label this-rule-label)
                             #f)))))))))))

(define (get-deriving-rule-label theory assignment)
  "Get the label of the rule that derives an assignment conclusion"
  (define lit (conclusion-literal assignment))
  (define rules (theory-rules-for-literal theory lit))
  ;; There should typically be exactly one rule for each assignment literal
  (if (null? rules)
      #f
      (rule-label (first rules))))

(define (filter-assignments-by-superiority assignments theory)
  "Remove inferior assignments using actual superiority relations from theory.
   When multiple agents are assigned to the same task, use superiorities to pick winner."
  (define sups (theory-superiorities theory))
  (define sup-hash (parse-superiorities-to-hash sups))
  (define by-task (make-hash))

  ;; Group assignments by task
  (for ([a assignments])
    (define task (extract-task-from-assignment (conclusion-literal a)))
    (hash-update! by-task task (λ (lst) (cons a lst)) '()))

  ;; For each task, if multiple assignments, check superiority relations
  (for/fold ([result '()])
            ([(task assigns) (in-hash by-task)])
    (define chosen
      (cond
        [(= 1 (length assigns)) (first assigns)]
        [else
         ;; Multiple assignments - check superiority relations
         ;; Build a list of (assignment . rule-label) pairs
         (define assigns-with-rules
           (for/list ([a assigns])
             (cons a (get-deriving-rule-label theory a))))

         ;; Find assignments whose rules are NOT inferior to any other in this group
         (define non-inferior
           (filter (λ (a-pair)
                     (define this-rule-label (cdr a-pair))
                     (define superiors (hash-ref sup-hash this-rule-label '()))
                     ;; This rule is non-inferior if no other rule in this group is superior to it
                     (not (ormap (λ (other-pair)
                                   (member (cdr other-pair) superiors))
                                 assigns-with-rules)))
                   assigns-with-rules))

         ;; Return the non-inferior assignments (should typically be 1)
         ;; If multiple still remain (no superiority relation between them), take first
         (if (null? non-inferior)
             (first assigns)  ; Fallback if no clear winner
             (car (first non-inferior)))]))
    (cons chosen result)))

(define (extract-next-actions theory conclusions)
  "Determine next actions from assignments and ready tasks, using proper superiority filtering"
  (define assignments (extract-assignments conclusions))
  (define ready (extract-ready-tasks conclusions))
  (define blocked (extract-blocked conclusions))

  ;; Get ready task names
  (define ready-tasks
    (for/list ([r ready])
      (extract-task-from-ready (conclusion-literal r))))

  ;; Get blocked task names (handles both blocked_ and blocked-)
  (define blocked-tasks
    (for/list ([b blocked])
      (define name (literal-name (conclusion-literal b)))
      (cond
        [(string-prefix? name "blocked_") (substring name 8)]
        [(string-prefix? name "blocked-") (substring name 8)]
        [(regexp-match #rx"blocked\\(([^)]+)\\)" name) => (λ (m) (second m))]
        [else name])))

  ;; Get completed task names (handles both completed_ and completed-)
  (define completed-tasks
    (for/list ([c conclusions]
               #:when (and (conclusion-positive? c)
                           (let ([name (literal->string (conclusion-literal c))])
                             (or (string-prefix? name "completed_")
                                 (string-prefix? name "completed-")))))
      (let ([name (literal->string (conclusion-literal c))])
        (substring name 10))))  ; Remove "completed_" or "completed-" prefix (both 10 chars)

  ;; Get claimed task names (handles both claimed_ and claimed-)
  (define claimed-tasks
    (for/list ([c conclusions]
               #:when (and (conclusion-positive? c)
                           (let ([name (literal->string (conclusion-literal c))])
                             (or (string-prefix? name "claimed_")
                                 (string-prefix? name "claimed-")))))
      (let ([name (literal->string (conclusion-literal c))])
        (substring name 8))))  ; Remove "claimed_" or "claimed-" prefix (both 8 chars)

  ;; Filter assignments: return those for ready tasks, exclude blocked, completed, and claimed
  (define filtered-by-task
    (if (null? ready)
        assignments
        (filter (λ (a)
                  (define task (extract-task-from-assignment (conclusion-literal a)))
                  (and (member task ready-tasks)
                       (not (member task blocked-tasks))
                       (not (member task completed-tasks))
                       (not (member task claimed-tasks))))
                assignments)))

  ;; Apply proper superiority filtering
  (filter-assignments-by-superiority filtered-by-task theory))

;; ============================================================================
;; Commands
;; ============================================================================

;; =============================================================================
;; Hence.run Commands (REQ-004)
;; =============================================================================

;; Helper to convert a superiority to SPL format
(define (superiority->spl-string sup)
  "Convert a superiority relation to SPL format (prefer r1 r2)"
  (define str (superiority->string sup))  ; Returns "r1 > r2"
  (define parts (string-split str " > "))
  (if (= (length parts) 2)
      (format "(prefer ~a ~a)" (dfl-to-spl-name (first parts)) (dfl-to-spl-name (second parts)))
      (format "; invalid superiority: ~a" str)))

(define (cmd-new [file #f])
  "Create a new hosted plan on hence.run.
   If file is provided, upload its claims to the new plan."
  (with-handlers ([exn:fail? (lambda (e)
                               (displayln (format "Error: ~a" (exn-message e)))
                               (exit 1))])
    ;; Get forms from file if provided (preserving meta statements)
    (define forms
      (if file
          (begin
            (unless (file-exists? file)
              (error 'cmd-new "File not found: ~a" file))
            (file->spl-forms file))
          '()))

    ;; Create plan on hence.run
    (define resp (hence-run-create))
    (define plan-id (hash-ref resp 'plan_id))
    (define caps (hash-ref resp 'capabilities))
    (define urls (hash-ref resp 'urls))

    ;; Store capabilities locally
    (store-plan-capabilities! plan-id
                              (hasheq 'admin (hash-ref caps 'admin)
                                      'append (hash-ref caps 'append)
                                      'read (hash-ref caps 'read)
                                      'created (current-seconds)))

    ;; If we have forms, append them to the plan
    (when (not (null? forms))
      (define append-token (hash-ref caps 'append))
      (define priv-key (load-or-create-identity!))
      (append-to-remote append-token forms priv-key)
      (printf "Uploaded ~a claims~n" (length forms)))

    ;; Output all URLs with labels
    (printf "append: ~a  (share with agents)~n" (hash-ref urls 'append))
    (printf "read:   ~a  (share with viewers)~n" (hash-ref urls 'read))
    (printf "admin:  ~a  (keep private)~n" (hash-ref urls 'admin))))

;; Helper to convert underscore naming to kebab-case (DFL -> SPL)
(define (dfl-to-spl-name name)
  "Convert DFL naming to SPL kebab-case (assignTo_models_coder -> assign-models-coder)"
  ;; Handle assignTo_ specially - convert to assign-
  (define converted
    (if (string-prefix? name "assignTo_")
        (string-append "assign-" (substring name 9))
        name))
  ;; Replace remaining underscores with hyphens
  (string-replace converted "_" "-"))

;; Helper to convert a literal to SPL format (handles negation and naming)
(define (literal->spl-string lit)
  "Convert a literal to SPL string, using (not ...) for negation and kebab-case naming"
  (define str (literal->string lit))
  ;; Check for negation symbols and convert to SPL format
  (cond
    [(string-prefix? str "¬")
     (format "(not ~a)" (dfl-to-spl-name (substring str 1)))]
    [(string-prefix? str "-")  ; alternate negation prefix
     (format "(not ~a)" (dfl-to-spl-name (substring str 1)))]
    [else (dfl-to-spl-name str)]))

;; Helper to convert a rule back to SPL string format
(define (rule->spl-string rule)
  "Convert a rule struct back to SPL string representation"
  ;; rule-head returns a list of literals, get the first one
  (define head-raw (rule-head rule))
  (define head (if (list? head-raw) (first head-raw) head-raw))
  (define body (rule-body rule))
  ;; Convert label to kebab-case for SPL
  (define label (dfl-to-spl-name (rule-label rule)))
  (define rtype (rule-rule-type rule))

  (cond
    ;; Fact (no body)
    [(eq? rtype RULE-TYPE-FACT)
     (format "(given ~a)" (literal->spl-string head))]
    ;; Strict rule: a, b -> c  (SPL uses 'always' for strict rules)
    [(eq? rtype RULE-TYPE-STRICT)
     (if (null? body)
         (format "(given ~a)" (literal->spl-string head))
         (format "(always ~a ~a ~a)"
                 label
                 (if (= 1 (length body))
                     (literal->spl-string (first body))
                     (format "(and ~a)" (string-join (map literal->spl-string body) " ")))
                 (literal->spl-string head)))]
    ;; Defeasible rule: a, b => c
    [(eq? rtype RULE-TYPE-DEFEASIBLE)
     (format "(normally ~a ~a ~a)"
             label
             (if (null? body)
                 "true"
                 (if (= 1 (length body))
                     (literal->spl-string (first body))
                     (format "(and ~a)" (string-join (map literal->spl-string body) " "))))
             (literal->spl-string head))]
    ;; Defeater: a, b ~> c
    [(eq? rtype RULE-TYPE-DEFEATER)
     (format "(except ~a ~a ~a)"
             label
             (if (null? body)
                 "true"
                 (if (= 1 (length body))
                     (literal->spl-string (first body))
                     (format "(and ~a)" (string-join (map literal->spl-string body) " "))))
             (literal->spl-string head))]
    [else (format "; unknown rule type: ~a" rule)]))

;; Helper to convert a meta property to SPL string
(define (meta-property->spl-string prop)
  "Convert a meta property (cons pair of key . value) to SPL string"
  (cond
    [(pair? prop)
     (define key (car prop))
     (define val (cdr prop))
     ;; Key might be string (from parser) - remove quotes if present
     (define key-str (if (string? key) key (~a key)))
     (cond
       [(string? val) (format "(~a ~s)" key-str val)]
       [(number? val) (format "(~a ~a)" key-str val)]
       [(boolean? val) (format "(~a ~a)" key-str (if val "true" "false"))]
       [else (format "(~a ~s)" key-str (~a val))])]
    [else (format "~s" prop)]))

;; Helper to convert an AST meta statement to SPL string
(define (ast-meta->spl-string meta-stmt)
  "Convert an ast-meta-stmt to SPL string representation"
  (define label (lang:ast-meta-stmt-label meta-stmt))
  (define props (lang:ast-meta-stmt-properties meta-stmt))
  (define props-str (string-join (map meta-property->spl-string props) "\n  "))
  (format "(meta ~a\n  ~a)" (dfl-to-spl-name label) props-str))

;; Helper to convert any AST statement to SPL string
(define (ast-statement->spl-string stmt)
  "Convert any AST statement type to SPL string"
  (cond
    [(lang:ast-meta-stmt? stmt)
     (ast-meta->spl-string stmt)]
    ;; Other AST types are handled after conversion to runtime
    [else #f]))

;; Extract all SPL forms from a file, preserving meta statements
(define (file->spl-forms file)
  "Parse file and return all statements as SPL strings, including meta"
  (define fmt (detect-format file))
  (cond
    [(eq? fmt 'spl)
     ;; For SPL files, parse to AST and extract all statements
     (define-values (ast errors) (lang:parse-spl-file file))
     (when (not (null? errors))
       (error 'file->spl-forms "SPL parse errors: ~a" errors))
     (define statements (lang:ast-theory-get-statements ast))
     ;; Convert theory for rules/superiorities, but also keep AST meta
     (define theory (lang:ground-theory (lang:spl-ast-to-theory ast)))
     (define all-rules (theory-all-rules theory))
     (define superiorities (theory-superiorities theory))
     ;; Collect meta statements from AST
     (define meta-stmts
       (filter lang:ast-meta-stmt? statements))
     ;; Combine: rules + superiorities + meta
     (append
      (for/list ([r all-rules])
        (rule->spl-string r))
      (for/list ([s superiorities])
        (superiority->spl-string s))
      (for/list ([m meta-stmts])
        (ast-meta->spl-string m)))]
    [else
     ;; For DFL files, parse to theory (no meta support in DFL)
     (define theory (parse-dfl-file file))
     (define all-rules (theory-all-rules theory))
     (define superiorities (theory-superiorities theory))
     (append
      (for/list ([r all-rules])
        (rule->spl-string r))
      (for/list ([s superiorities])
        (superiority->spl-string s)))]))

(define (cmd-cp src [dst #f])
  "Copy plans between local and remote.
   Remote -> Local: hence cp https://hence.run/p/... [local.spl]
   Local -> Remote: hence cp local.spl https://hence.run/p/..."
  (with-handlers ([exn:fail? (lambda (e)
                               (displayln (format "Error: ~a" (exn-message e)))
                               (exit 1))])
    (define src-is-url? (hence-run-url? src))
    (define dst-is-url? (and dst (hence-run-url? dst)))

    (cond
      ;; Remote -> Local
      [src-is-url?
       (define token (extract-token-from-url src))
       (define forms (fetch-remote-log token))
       (define output-file
         (or dst
             (string-append (or token "plan") ".spl")))
       ;; Write forms to file
       (call-with-output-file output-file
         (lambda (out)
           (for ([form forms])
             (displayln form out)))
         #:exists 'replace)
       (printf "Copied ~a claims to ~a~n" (length forms) output-file)]

      ;; Local -> Remote
      [(and (not src-is-url?) dst-is-url?)
       (unless (file-exists? src)
         (error 'cmd-cp "File not found: ~a" src))
       (define token (extract-token-from-url dst))
       ;; Load local file
       (define theory (parse-dfl-file src))
       (define forms (for/list ([r (theory-all-rules theory)])
                       (rule->spl-string r)))
       ;; Get identity for signing
       (define priv-key (load-or-create-identity!))
       ;; Append to remote
       (append-to-remote token forms priv-key)
       (printf "Appended ~a claims~n" (length forms))]

      ;; Local -> Local (just copy file)
      [(and (not src-is-url?) (not dst-is-url?) dst)
       (copy-file src dst #t)
       (printf "Copied ~a to ~a~n" src dst)]

      [else
       (displayln "Usage: hence cp <src> [dst]")
       (displayln "  hence cp https://hence.run/p/... [local.spl]")
       (displayln "  hence cp local.spl https://hence.run/p/...")
       (exit 1)])))

(define (cmd-ls #:verbose [verbose? #f])
  "List hosted plans with stored admin capabilities.
   With #:verbose #t, shows all capability URLs (append, read, admin)."
  (define plans (list-stored-plans))
  (if (null? plans)
      (displayln "No hosted plans stored.")
      (if verbose?
          ;; Verbose mode: show all capability URLs
          (for ([(id caps) (in-hash (make-immutable-hash plans))])
            (define created (hash-ref caps 'created #f))
            (define created-str
              (if created
                  (let ([d (seconds->date created)])
                    (format "~a-~a-~a"
                            (date-year d)
                            (~a (date-month d) #:min-width 2 #:pad-string "0")
                            (~a (date-day d) #:min-width 2 #:pad-string "0")))
                  "unknown"))
            (printf "~a (created ~a)~n" id created-str)
            (printf "  append: https://hence.run/p/~a~n" (hash-ref caps 'append ""))
            (printf "  read:   https://hence.run/p/~a~n" (hash-ref caps 'read ""))
            (printf "  admin:  https://hence.run/p/~a~n" (hash-ref caps 'admin ""))
            (newline))
          ;; Normal mode: compact table
          (begin
            (printf "~a~a~a~n"
                    (~a "PLAN" #:min-width 40)
                    (~a "CREATED" #:min-width 24)
                    "URL")
            (printf "~a~n" (make-string 80 #\-))
            (for ([(id caps) (in-hash (make-immutable-hash plans))])
              (define created (hash-ref caps 'created #f))
              (define created-str
                (if created
                    (let ([d (seconds->date created)])
                      (format "~a-~a-~a"
                              (date-year d)
                              (~a (date-month d) #:min-width 2 #:pad-string "0")
                              (~a (date-day d) #:min-width 2 #:pad-string "0")))
                    "unknown"))
              (define append-token (hash-ref caps 'append ""))
              (printf "~a~a~a~n"
                      (~a id #:min-width 40)
                      (~a created-str #:min-width 24)
                      (format "https://hence.run/p/~a" append-token)))))))

(define (cmd-rm url)
  "Archive a hosted plan (requires admin capability)."
  (with-handlers ([exn:fail? (lambda (e)
                               (displayln (format "Error: ~a" (exn-message e)))
                               (exit 1))])
    (define token (extract-token-from-url url))
    (unless token
      (error 'cmd-rm "Invalid hence.run URL: ~a" url))

    ;; Try to find admin token in stored capabilities
    ;; The token in the URL might be read/append, we need admin
    (define plans (list-stored-plans))
    (define admin-token
      (or
       ;; Check if the URL token itself is admin
       token
       ;; Try to find in stored plans
       (for/or ([(id caps) (in-hash (make-immutable-hash plans))])
         (define stored-admin (hash-ref caps 'admin #f))
         (and stored-admin
              (or (equal? token (hash-ref caps 'append #f))
                  (equal? token (hash-ref caps 'read #f)))
              stored-admin))))

    ;; POST to /archive
    (hence-run-post "/archive" admin-token (hasheq))

    ;; Remove from local storage if we have it stored
    (for ([(id caps) (in-hash (make-immutable-hash plans))])
      (when (or (equal? token (hash-ref caps 'admin #f))
                (equal? token (hash-ref caps 'append #f))
                (equal? token (hash-ref caps 'read #f)))
        (remove-plan-capabilities! (symbol->string id))))

    (displayln "Archived")))

;; =============================================================================
;; Standard Commands
;; =============================================================================

(define (cmd-status file)
  "Show all conclusions"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (display-conclusions conclusions))

;; =============================================================================
;; Trust-Weighted Status Command
;; =============================================================================

(define (cmd-status-trust file #:policy-file [policy-file #f] #:format [fmt 'human])
  "Show conclusions with trust weights using trust-weighted reasoning"
  (define theory (parse-dfl-file file))

  ;; Load trust policy (either from separate file or extract from theory)
  (define policy-theory
    (if policy-file
        (parse-dfl-file policy-file)
        theory))  ; Use same theory for simple cases

  ;; Perform trust-weighted reasoning
  (define weighted-conclusions (trust:reason-with-trust theory policy-theory))

  (case fmt
    [(json)
     (displayln (jsexpr->string
                 (hasheq 'conclusions
                         (for/list ([wc weighted-conclusions])
                           (hasheq 'literal (literal->string (tstructs:weighted-conclusion-literal wc))
                                   'type (symbol->string
                                          (let ([ct (tstructs:weighted-conclusion-conclusion-type wc)])
                                            (cond
                                              [(eq? ct CONCLUSION-DEFINITE-PROVABLE) '+D]
                                              [(eq? ct CONCLUSION-DEFEASIBLE-PROVABLE) '+d]
                                              [else 'unknown])))
                                   'degree (tstructs:weighted-conclusion-degree wc)
                                   'sources (for/list ([s (set->list (tstructs:weighted-conclusion-sources wc))])
                                              (format "~a" s))
                                   'thresholds (hash->list (tstructs:weighted-conclusion-above-threshold? wc)))))))]
    [else
     (displayln "═══ TRUST-WEIGHTED CONCLUSIONS ═══")
     (newline)
     (if (null? weighted-conclusions)
         (displayln "  (no conclusions)")
         (for ([wc weighted-conclusions])
           (let* ([lit (tstructs:weighted-conclusion-literal wc)]
                  [ct (tstructs:weighted-conclusion-conclusion-type wc)]
                  [degree (tstructs:weighted-conclusion-degree wc)]
                  [sources (tstructs:weighted-conclusion-sources wc)]
                  [thresh (tstructs:weighted-conclusion-above-threshold? wc)]
                  [prefix (cond
                            [(eq? ct CONCLUSION-DEFINITE-PROVABLE) "+D"]
                            [(eq? ct CONCLUSION-DEFEASIBLE-PROVABLE) "+d"]
                            [else "  "])])
             (printf "  ~a ~a~n" prefix (literal->string lit))
             (printf "      Trust degree: ~a~n" (real->decimal-string degree 2))
             (unless (set-empty? sources)
               (printf "      Sources: ~a~n" (string-join
                                              (for/list ([s (set->list sources)])
                                                (tsource:source->string s))
                                              ", ")))
             (unless (hash-empty? thresh)
               (printf "      Thresholds: ~a~n"
                       (string-join
                        (for/list ([(k v) (in-hash thresh)])
                          (format "~a=~a" k (if v "pass" "fail")))
                        ", "))))))
     (newline)
     (printf "Total: ~a weighted conclusions~n" (length weighted-conclusions))]))

;; =============================================================================
;; Temporal Query Support
;; =============================================================================

;; Parse ISO timestamp to seconds since epoch
(define (iso-timestamp->seconds ts-str)
  "Parse ISO8601 timestamp string to seconds since epoch"
  (with-handlers ([exn:fail? (λ (e) #f)])
    (match (regexp-match #px"^(\\d{4})-(\\d{2})-(\\d{2})T(\\d{2}):(\\d{2}):(\\d{2})" ts-str)
      [(list _ year month day hour minute second)
       (let ([d (make-date (string->number second)
                           (string->number minute)
                           (string->number hour)
                           (string->number day)
                           (string->number month)
                           (string->number year)
                           0 0 #f 0)])
         (date->seconds d))]
      [_ #f])))

;; Get timestamp from a rule's annotations
(define (rule-timestamp r)
  "Extract timestamp from rule annotations, return as seconds or #f"
  (define annots (get-rule-annotations r))
  (define ts-str (annotations-ref annots "timestamp" #f))
  (and ts-str (iso-timestamp->seconds ts-str)))

;; Check if a rule was asserted before a given time
(define (rule-active-at? r time-secs)
  "Check if a rule was asserted at or before the given time"
  (define ts (rule-timestamp r))
  (or (not ts)  ; No timestamp means always active
      (<= ts time-secs)))

;; Filter conclusions to those active at a given time
(define (filter-conclusions-by-time conclusions theory time-secs)
  "Filter conclusions to those derived from rules active at the given time"
  (define active-rules
    (filter (λ (r) (rule-active-at? r time-secs))
            (theory-all-rules theory)))
  (define active-labels (map rule-label active-rules))
  ;; Filter conclusions - keep those whose deriving rules were active
  (filter (λ (c)
            (let* ([lit (conclusion-literal c)]
                   [rules (theory-rules-for-literal theory lit)])
              (or (null? rules)  ; Facts
                  (ormap (λ (r) (member (rule-label r) active-labels)) rules))))
          conclusions))

(define (cmd-status-temporal file time-str #:format [fmt 'human])
  "Show conclusions active at a specific time (supports ISO8601 or 'now')"
  (define time-secs
    (if (equal? time-str "now")
        (current-seconds)
        (or (iso-timestamp->seconds time-str)
            (string->number time-str)
            (begin
              (printf "Error: Invalid time format '~a'. Use ISO8601 (YYYY-MM-DDTHH:MM:SS) or 'now'.~n" time-str)
              (exit 1)))))

  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define filtered (filter-conclusions-by-time conclusions theory time-secs))

  (case fmt
    [(json)
     (displayln (jsexpr->string
                 (hasheq 'query_time time-str
                         'query_seconds time-secs
                         'conclusions
                         (for/list ([c filtered]
                                    #:when (conclusion-positive? c))
                           (hasheq 'literal (literal->string (conclusion-literal c))
                                   'type (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
                                             "+D" "+d"))))))]
    [else
     (displayln "═══ TEMPORAL QUERY ═══")
     (printf "Active at: ~a~n" time-str)
     (when (equal? time-str "now")
       (printf "           (~a seconds since epoch)~n" time-secs))
     (newline)
     (define positive-concs (filter conclusion-positive? filtered))
     (if (null? positive-concs)
         (displayln "  (no conclusions)")
         (for ([c positive-concs])
           (let ([prefix (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
                             "+D" "+d")])
             (printf "  ~a ~a~n" prefix (literal->string (conclusion-literal c))))))
     (newline)
     (printf "Total: ~a conclusions active at ~a~n" (length positive-concs) time-str)]))

(define (cmd-next file)
  "Show next actions"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (displayln "Next actions:")
  (define next (extract-next-actions theory conclusions))
  (if (null? next)
      (displayln "  (no actions available)")
      (for ([a next] [i (in-naturals 1)])
        (printf "  ~a. ~a~n" i (literal->string (conclusion-literal a))))))

(define (cmd-assign file)
  "Show agent assignments (excludes completed tasks, filters by superiority)"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (displayln "Agent assignments:")
  (define assignments (extract-assignments conclusions))
  (define filtered-completed (filter-assignments-for-completed assignments conclusions))
  (define filtered (filter-assignments-by-superiority filtered-completed theory))
  (if (null? filtered)
      (displayln "  (no assignments)")
      (for-each display-conclusion filtered)))

(define (cmd-complete file task-raw agent)
  "Add completion fact and re-reason (validates task exists, idempotent)"
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Detect format (SPL for remote, detect from extension for local)
  (define fmt (if is-remote? 'spl (detect-format file)))
  ;; Strip task prefix if provided (handles both task_ and task-)
  (define task (strip-task-prefix task-raw fmt))
  (define-values (theory conclusions _fmt) (load-and-reason file))
  ;; Use format-appropriate literals for lookup
  (define task-literal (format-literal "task" task fmt))
  (define completed-literal (format-literal "completed" task fmt))

  ;; Check if task_<name> exists in conclusions
  (define task-exists?
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) task-literal)))
           conclusions))

  ;; Check if already completed
  (define already-completed?
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) completed-literal)))
           conclusions))

  ;; Determine task prefix for this format
  (define task-prefix (string-append "task" (format-separator fmt)))

  (cond
    [(not task-exists?)
     ;; Task doesn't exist - show error
     (printf "Error: Task '~a' not found in plan.~n" task)
     (printf "Expected fact: ~a~n" task-literal)
     (newline)
     (displayln "Available tasks:")
     (let ([seen (mutable-set)])
       (for ([c conclusions]
             #:when (and (conclusion-positive? c)
                         (string-prefix? (literal->string (conclusion-literal c)) task-prefix)))
         (let ([task-name (literal->string (conclusion-literal c))])
           (unless (set-member? seen task-name)
             (set-add! seen task-name)
             (printf "  ~a~n" task-name)))))
     (exit 1)]
    [already-completed?
     ;; Already completed - idempotent, just show status
     (printf "Task '~a' is already completed.~n" task)
     (newline)
     (cmd-next file)]
    [else
     ;; Task exists, not completed - add completion fact
     (define timestamp (format-iso-timestamp))
     (cond
       [is-remote?
        ;; Remote: sign and POST to /append
        (define token (extract-token-from-url file))
        (define priv-key (load-or-create-identity!))
        (define form (format "(given completed-~a)" task))
        (with-handlers ([exn:fail? (lambda (e)
                                     (displayln (format "Error: ~a" (exn-message e)))
                                     (exit 1))])
          (append-to-remote token (list form) priv-key))
        (printf "Completed: ~a~n" task)
        (newline)
        (cmd-next file)]
       [else
        ;; Local: append to file
        (define new-content
          (if (eq? fmt 'spl)
              ;; SPL format with claims wrapper
              (format "\n(claims agent:~a\n  :at ~s\n  (given completed-~a))\n"
                      agent timestamp task)
              ;; DFL format - simple fact with comment
              (format "\n# Completed by ~a at ~a\n>> completed_~a\n"
                      agent timestamp task)))
        (display-to-file new-content file #:exists 'append)
        (if (eq? fmt 'spl)
            (printf "Added: (claims agent:~a :at ~s (given completed-~a))~n" agent timestamp task)
            (printf "Added: >> completed_~a  (by ~a at ~a)~n" task agent timestamp))
        (newline)
        (cmd-next file)])]))

;; Helper to find all block/unblock versions for a task
(define (find-block-versions conclusions task fmt)
  "Find all version numbers for block-v* and unblock-v* facts for a task.
   Returns (values max-version last-action block-versions unblock-versions)."
  (define sep (format-separator fmt))
  ;; Use ^ to anchor at start, preventing "unblock-v" from matching "block-v"
  (define block-pattern (regexp (format "^block-v([0-9]+)~a~a$" sep (regexp-quote task))))
  (define unblock-pattern (regexp (format "^unblock-v([0-9]+)~a~a$" sep (regexp-quote task))))
  (define max-ver 0)
  (define last-action #f)
  (define block-versions '())
  (define unblock-versions '())
  (for ([c conclusions])
    (when (conclusion-positive? c)
      (define lit-str (literal->string (conclusion-literal c)))
      (define block-match (regexp-match block-pattern lit-str))
      (define unblock-match (regexp-match unblock-pattern lit-str))
      (when block-match
        (define ver (string->number (cadr block-match)))
        (set! block-versions (cons ver block-versions))
        (when (> ver max-ver)
          (set! max-ver ver)
          (set! last-action 'block)))
      (when unblock-match
        (define ver (string->number (cadr unblock-match)))
        (set! unblock-versions (cons ver unblock-versions))
        (when (> ver max-ver)
          (set! max-ver ver)
          (set! last-action 'unblock)))))
  (values max-ver last-action block-versions unblock-versions))

;; Helper to find all claim/unclaim versions for a task
(define (find-claim-versions conclusions task fmt)
  "Find all version numbers for claim-v* and unclaim-v* facts for a task.
   Returns (values max-version last-action claim-versions unclaim-versions)."
  (define sep (format-separator fmt))
  ;; Use ^ to anchor at start, preventing "unclaim-v" from matching "claim-v"
  (define claim-pattern (regexp (format "^claim-v([0-9]+)~a~a$" sep (regexp-quote task))))
  (define unclaim-pattern (regexp (format "^unclaim-v([0-9]+)~a~a$" sep (regexp-quote task))))
  (define max-ver 0)
  (define last-action #f)
  (define claim-versions '())
  (define unclaim-versions '())
  (for ([c conclusions])
    (when (conclusion-positive? c)
      (define lit-str (literal->string (conclusion-literal c)))
      (define claim-match (regexp-match claim-pattern lit-str))
      (define unclaim-match (regexp-match unclaim-pattern lit-str))
      (when claim-match
        (define ver (string->number (cadr claim-match)))
        (set! claim-versions (cons ver claim-versions))
        (when (> ver max-ver)
          (set! max-ver ver)
          (set! last-action 'claim)))
      (when unclaim-match
        (define ver (string->number (cadr unclaim-match)))
        (set! unclaim-versions (cons ver unclaim-versions))
        (when (> ver max-ver)
          (set! max-ver ver)
          (set! last-action 'unclaim)))))
  (values max-ver last-action claim-versions unclaim-versions))

(define (cmd-block file task-raw reason agent)
  "Add versioned block using chain cancellation pattern.
   Uses state intermediates to avoid weak teammate problem in defeasible logic.
   Pattern:
   - r-state-vN: block-vN => state-blocked-vN
   - r-chain-vN: state-blocked-vN => blocked (derived via chain)
   - r-cancel-vM: block-vN => (not state-unblocked-vM) (cancels previous unblock state)
   - prefer r-cancel-vM r-state-vM (cancel beats state rule)
   - prefer r-chain-vN r-unblocked-vM (chain beats previous unblocked rule)"
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Detect format (SPL for remote, detect from extension for local)
  (define fmt (if is-remote? 'spl (detect-format file)))
  ;; Strip task prefix if provided (handles both task_ and task-)
  (define task (strip-task-prefix task-raw fmt))
  (define timestamp (format-iso-timestamp))

  ;; Find current max version and all versions
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (max-ver last-action block-versions unblock-versions)
    (find-block-versions conclusions task fmt))
  (define new-ver (add1 max-ver))
  (define sep (if (eq? fmt 'spl) "-" "_"))

  (cond
    [(eq? last-action 'block)
     (printf "Task '~a' is already blocked (v~a).~n" task max-ver)
     (newline)
     (cmd-next file)]
    [else
     ;; Find the most recent unblock version (if any)
     (define prev-unblock-ver (if (null? unblock-versions) #f (apply max unblock-versions)))

     (cond
       [is-remote?
        ;; Remote: sign and POST to /append (always SPL format)
        (define token (extract-token-from-url file))
        (define priv-key (load-or-create-identity!))
        (define forms
          (if prev-unblock-ver
              ;; Has previous unblock - use chain cancellation pattern
              (list
               (format "(given block-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a block-v~a-~a state-blocked-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-chain-v~a-~a state-blocked-v~a-~a blocked-~a)" new-ver task new-ver task task)
               (format "(normally r-cancel-v~a-~a block-v~a-~a (not state-unblocked-v~a-~a))" prev-unblock-ver task new-ver task prev-unblock-ver task)
               (format "(prefer r-cancel-v~a-~a r-state-v~a-~a)" prev-unblock-ver task prev-unblock-ver task)
               (format "(prefer r-chain-v~a-~a r-unblocked-v~a-~a)" new-ver task prev-unblock-ver task))
              ;; First block - simple chain pattern
              (list
               (format "(given block-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a block-v~a-~a state-blocked-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-chain-v~a-~a state-blocked-v~a-~a blocked-~a)" new-ver task new-ver task task))))
        (with-handlers ([exn:fail? (lambda (e)
                                     (displayln (format "Error: ~a" (exn-message e)))
                                     (exit 1))])
          (append-to-remote token forms priv-key))
        (printf "Blocked: ~a v~a (reason: ~a)~n" task new-ver reason)
        (newline)
        (cmd-next file)]
       [else
        ;; Local: append to file
        (define new-content
          (if (eq? fmt 'spl)
              ;; SPL format with claims wrapper
              (if prev-unblock-ver
                  ;; Has previous unblock - use chain cancellation pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  :note ~s\n  (given block-v~a-~a)\n  (normally r-state-v~a-~a block-v~a-~a state-blocked-v~a-~a)\n  (normally r-chain-v~a-~a state-blocked-v~a-~a blocked-~a)\n  (normally r-cancel-v~a-~a block-v~a-~a (not state-unblocked-v~a-~a))\n  (prefer r-cancel-v~a-~a r-state-v~a-~a)\n  (prefer r-chain-v~a-~a r-unblocked-v~a-~a))\n"
                          agent timestamp reason
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task
                          prev-unblock-ver task new-ver task prev-unblock-ver task
                          prev-unblock-ver task prev-unblock-ver task
                          new-ver task prev-unblock-ver task)
                  ;; First block - simple chain pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  :note ~s\n  (given block-v~a-~a)\n  (normally r-state-v~a-~a block-v~a-~a state-blocked-v~a-~a)\n  (normally r-chain-v~a-~a state-blocked-v~a-~a blocked-~a))\n"
                          agent timestamp reason
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))
              ;; DFL format
              (if prev-unblock-ver
                  ;; Has previous unblock - use chain cancellation pattern
                  (format "\n# Blocked by ~a at ~a: ~a\n>> block_v~a_~a\nr_state_v~a_~a: block_v~a_~a => state_blocked_v~a_~a\nr_chain_v~a_~a: state_blocked_v~a_~a => blocked_~a\nr_cancel_v~a_~a: block_v~a_~a => ~state_unblocked_v~a_~a\nr_cancel_v~a_~a > r_state_v~a_~a\nr_chain_v~a_~a > r_unblocked_v~a_~a\n"
                          agent timestamp reason
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task
                          prev-unblock-ver task new-ver task prev-unblock-ver task
                          prev-unblock-ver task prev-unblock-ver task
                          new-ver task prev-unblock-ver task)
                  ;; First block - simple chain pattern
                  (format "\n# Blocked by ~a at ~a: ~a\n>> block_v~a_~a\nr_state_v~a_~a: block_v~a_~a => state_blocked_v~a_~a\nr_chain_v~a_~a: state_blocked_v~a_~a => blocked_~a\n"
                          agent timestamp reason
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))))
        (display-to-file new-content file #:exists 'append)
        (if (eq? fmt 'spl)
            (begin
              (printf "Added: (claims agent:~a :at ~s :note ~s ...)~n" agent timestamp reason)
              (printf "  (given block-v~a-~a)~n" new-ver task)
              (printf "  (normally r-state-v~a-~a block-v~a-~a state-blocked-v~a-~a)~n" new-ver task new-ver task new-ver task)
              (printf "  (normally r-chain-v~a-~a state-blocked-v~a-~a blocked-~a)~n" new-ver task new-ver task task)
              (when prev-unblock-ver
                (printf "  (normally r-cancel-v~a-~a block-v~a-~a (not state-unblocked-v~a-~a))~n" prev-unblock-ver task new-ver task prev-unblock-ver task)
                (printf "  (prefer r-cancel-v~a-~a r-state-v~a-~a)~n" prev-unblock-ver task prev-unblock-ver task)
                (printf "  (prefer r-chain-v~a-~a r-unblocked-v~a-~a)~n" new-ver task prev-unblock-ver task)))
            (begin
              (printf "Added: >> block_v~a_~a  (by ~a at ~a: ~a)~n" new-ver task agent timestamp reason)
              (printf "  r_state_v~a_~a: block_v~a_~a => state_blocked_v~a_~a~n" new-ver task new-ver task new-ver task)
              (printf "  r_chain_v~a_~a: state_blocked_v~a_~a => blocked_~a~n" new-ver task new-ver task task)
              (when prev-unblock-ver
                (printf "  r_cancel_v~a_~a: block_v~a_~a => ~state_unblocked_v~a_~a~n" prev-unblock-ver task new-ver task prev-unblock-ver task)
                (printf "  r_cancel_v~a_~a > r_state_v~a_~a~n" prev-unblock-ver task prev-unblock-ver task)
                (printf "  r_chain_v~a_~a > r_unblocked_v~a_~a~n" new-ver task prev-unblock-ver task))))
        (newline)
        (cmd-next file)])]))

(define (cmd-claim file task-raw agent)
  "Add versioned claim using chain cancellation pattern.
   Uses state intermediates to avoid weak teammate problem in defeasible logic.
   Pattern:
   - r-state-vN: claim-vN => state-claimed-vN
   - r-chain-vN: state-claimed-vN => claimed (derived via chain)
   - r-cancel-vM: claim-vN => (not state-unclaimed-vM) (cancels previous unclaim state)
   - prefer r-cancel-vM r-state-vM (cancel beats state rule)
   - prefer r-chain-vN r-unclaimed-vM (chain beats previous unclaimed rule)"
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Detect format (SPL for remote, detect from extension for local)
  (define fmt (if is-remote? 'spl (detect-format file)))
  ;; Strip task prefix if provided (handles both task_ and task-)
  (define task (strip-task-prefix task-raw fmt))
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define timestamp (format-iso-timestamp))

  ;; Use format-appropriate literals for lookup
  (define task-literal (format-literal "task" task fmt))
  (define claimed-literal (format-literal "claimed" task fmt))
  (define task-prefix (string-append "task" (format-separator fmt)))

  ;; Check if task exists
  (define task-exists?
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) task-literal)))
           conclusions))

  ;; Find current max version and all versions
  (define-values (max-ver last-action claim-versions unclaim-versions)
    (find-claim-versions conclusions task fmt))
  (define new-ver (add1 max-ver))

  ;; Find the most recent unclaim version (if any)
  (define prev-unclaim-ver (if (null? unclaim-versions) #f (apply max unclaim-versions)))

  (cond
    [(not task-exists?)
     (printf "Error: Task '~a' not found in plan.~n" task)
     (printf "Expected fact: ~a~n" task-literal)
     (newline)
     (displayln "Available tasks:")
     (let ([seen (mutable-set)])
       (for ([c conclusions]
             #:when (and (conclusion-positive? c)
                         (string-prefix? (literal->string (conclusion-literal c)) task-prefix)))
         (let ([task-name (literal->string (conclusion-literal c))])
           (unless (set-member? seen task-name)
             (set-add! seen task-name)
             (printf "  ~a~n" task-name)))))
     (exit 1)]
    [(eq? last-action 'claim)
     (printf "Task '~a' is already claimed (v~a).~n" task max-ver)
     (newline)
     (cmd-next file)]
    [else
     (cond
       [is-remote?
        ;; Remote: sign and POST to /append (always SPL format)
        (define token (extract-token-from-url file))
        (define priv-key (load-or-create-identity!))
        (define forms
          (if prev-unclaim-ver
              ;; Has previous unclaim - use chain cancellation pattern
              (list
               (format "(given claim-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a claim-v~a-~a state-claimed-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-chain-v~a-~a state-claimed-v~a-~a claimed-~a)" new-ver task new-ver task task)
               (format "(normally r-cancel-v~a-~a claim-v~a-~a (not state-unclaimed-v~a-~a))" prev-unclaim-ver task new-ver task prev-unclaim-ver task)
               (format "(prefer r-cancel-v~a-~a r-state-v~a-~a)" prev-unclaim-ver task prev-unclaim-ver task)
               (format "(prefer r-chain-v~a-~a r-unclaimed-v~a-~a)" new-ver task prev-unclaim-ver task))
              ;; First claim - simple chain pattern
              (list
               (format "(given claim-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a claim-v~a-~a state-claimed-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-chain-v~a-~a state-claimed-v~a-~a claimed-~a)" new-ver task new-ver task task))))
        (with-handlers ([exn:fail? (lambda (e)
                                     (displayln (format "Error: ~a" (exn-message e)))
                                     (exit 1))])
          (append-to-remote token forms priv-key))
        (printf "Claimed: ~a v~a~n" task new-ver)
        (newline)
        (cmd-next file)]
       [else
        ;; Local: append to file
        (define new-content
          (if (eq? fmt 'spl)
              ;; SPL format with claims wrapper
              (if prev-unclaim-ver
                  ;; Has previous unclaim - use chain cancellation pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  (given claim-v~a-~a)\n  (normally r-state-v~a-~a claim-v~a-~a state-claimed-v~a-~a)\n  (normally r-chain-v~a-~a state-claimed-v~a-~a claimed-~a)\n  (normally r-cancel-v~a-~a claim-v~a-~a (not state-unclaimed-v~a-~a))\n  (prefer r-cancel-v~a-~a r-state-v~a-~a)\n  (prefer r-chain-v~a-~a r-unclaimed-v~a-~a))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task
                          prev-unclaim-ver task new-ver task prev-unclaim-ver task
                          prev-unclaim-ver task prev-unclaim-ver task
                          new-ver task prev-unclaim-ver task)
                  ;; First claim - simple chain pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  (given claim-v~a-~a)\n  (normally r-state-v~a-~a claim-v~a-~a state-claimed-v~a-~a)\n  (normally r-chain-v~a-~a state-claimed-v~a-~a claimed-~a))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))
              ;; DFL format
              (if prev-unclaim-ver
                  ;; Has previous unclaim - use chain cancellation pattern
                  (format "\n# Claimed by ~a at ~a\n>> claim_v~a_~a\nr_state_v~a_~a: claim_v~a_~a => state_claimed_v~a_~a\nr_chain_v~a_~a: state_claimed_v~a_~a => claimed_~a\nr_cancel_v~a_~a: claim_v~a_~a => ~state_unclaimed_v~a_~a\nr_cancel_v~a_~a > r_state_v~a_~a\nr_chain_v~a_~a > r_unclaimed_v~a_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task
                          prev-unclaim-ver task new-ver task prev-unclaim-ver task
                          prev-unclaim-ver task prev-unclaim-ver task
                          new-ver task prev-unclaim-ver task)
                  ;; First claim - simple chain pattern
                  (format "\n# Claimed by ~a at ~a\n>> claim_v~a_~a\nr_state_v~a_~a: claim_v~a_~a => state_claimed_v~a_~a\nr_chain_v~a_~a: state_claimed_v~a_~a => claimed_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))))
        (display-to-file new-content file #:exists 'append)
        (if (eq? fmt 'spl)
            (begin
              (printf "Added: (claims agent:~a :at ~s ...)~n" agent timestamp)
              (printf "  (given claim-v~a-~a)~n" new-ver task)
              (printf "  (normally r-state-v~a-~a claim-v~a-~a state-claimed-v~a-~a)~n" new-ver task new-ver task new-ver task)
              (printf "  (normally r-chain-v~a-~a state-claimed-v~a-~a claimed-~a)~n" new-ver task new-ver task task)
              (when prev-unclaim-ver
                (printf "  (normally r-cancel-v~a-~a claim-v~a-~a (not state-unclaimed-v~a-~a))~n" prev-unclaim-ver task new-ver task prev-unclaim-ver task)
                (printf "  (prefer r-cancel-v~a-~a r-state-v~a-~a)~n" prev-unclaim-ver task prev-unclaim-ver task)
                (printf "  (prefer r-chain-v~a-~a r-unclaimed-v~a-~a)~n" new-ver task prev-unclaim-ver task)))
            (begin
              (printf "Added: >> claim_v~a_~a  (by ~a at ~a)~n" new-ver task agent timestamp)
              (printf "  r_state_v~a_~a: claim_v~a_~a => state_claimed_v~a_~a~n" new-ver task new-ver task new-ver task)
              (printf "  r_chain_v~a_~a: state_claimed_v~a_~a => claimed_~a~n" new-ver task new-ver task task)
              (when prev-unclaim-ver
                (printf "  r_cancel_v~a_~a: claim_v~a_~a => ~state_unclaimed_v~a_~a~n" prev-unclaim-ver task new-ver task prev-unclaim-ver task)
                (printf "  r_cancel_v~a_~a > r_state_v~a_~a~n" prev-unclaim-ver task prev-unclaim-ver task)
                (printf "  r_chain_v~a_~a > r_unclaimed_v~a_~a~n" new-ver task prev-unclaim-ver task))))
        (newline)
        (cmd-next file)])]))

(define (cmd-unclaim file task-raw agent)
  "Add versioned unclaim using chain cancellation pattern.
   Uses state intermediates to avoid weak teammate problem in defeasible logic.
   Pattern:
   - r-state-vN: unclaim-vN => state-unclaimed-vN
   - r-cancel-vM: unclaim-vN => (not state-claimed-vM) (cancels previous claim state)
   - prefer r-cancel-vM r-state-vM (cancel beats state rule)
   - r-unclaimed-vN: unclaim-vN => (not claimed)
   - prefer r-unclaimed-vN r-chain-vM (unclaimed beats previous chain rule)"
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Detect format (SPL for remote, detect from extension for local)
  (define fmt (if is-remote? 'spl (detect-format file)))
  ;; Strip task prefix if provided (handles both task_ and task-)
  (define task (strip-task-prefix task-raw fmt))
  ;; Use format-appropriate literals for lookup
  (define claimed-literal (format-literal "claimed" task fmt))

  ;; Check current state and find all versions
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (max-ver last-action claim-versions unclaim-versions)
    (find-claim-versions conclusions task fmt))
  (define new-ver (add1 max-ver))

  (define is-claimed?
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) claimed-literal)))
           conclusions))

  ;; Find the most recent claim version (if any)
  (define prev-claim-ver (if (null? claim-versions) #f (apply max claim-versions)))

  (cond
    [(eq? last-action 'unclaim)
     (printf "Task '~a' is already unclaimed (v~a).~n" task max-ver)
     (newline)
     (cmd-next file)]
    [(and (not is-claimed?) (= max-ver 0))
     (printf "Task '~a' is not currently claimed.~n" task)
     (newline)
     (cmd-next file)]
    [else
     (define timestamp (format-iso-timestamp))
     (cond
       [is-remote?
        ;; Remote: sign and POST to /append
        (define token (extract-token-from-url file))
        (define priv-key (load-or-create-identity!))
        (define forms
          (if prev-claim-ver
              ;; Has previous claim - use chain cancellation pattern
              (list
               (format "(given unclaim-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a unclaim-v~a-~a state-unclaimed-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-cancel-v~a-~a unclaim-v~a-~a (not state-claimed-v~a-~a))" prev-claim-ver task new-ver task prev-claim-ver task)
               (format "(prefer r-cancel-v~a-~a r-state-v~a-~a)" prev-claim-ver task prev-claim-ver task)
               (format "(normally r-unclaimed-v~a-~a unclaim-v~a-~a (not claimed-~a))" new-ver task new-ver task task)
               (format "(prefer r-unclaimed-v~a-~a r-chain-v~a-~a)" new-ver task prev-claim-ver task))
              ;; No previous claim (shouldn't happen in normal flow, but handle it)
              (list
               (format "(given unclaim-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a unclaim-v~a-~a state-unclaimed-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-unclaimed-v~a-~a unclaim-v~a-~a (not claimed-~a))" new-ver task new-ver task task))))
        (with-handlers ([exn:fail? (lambda (e)
                                     (displayln (format "Error: ~a" (exn-message e)))
                                     (exit 1))])
          (append-to-remote token forms priv-key))
        (printf "Unclaimed: ~a v~a~n" task new-ver)
        (newline)
        (cmd-next file)]
       [else
        ;; Local: append to file
        (define new-content
          (if (eq? fmt 'spl)
              ;; SPL format with claims wrapper
              (if prev-claim-ver
                  ;; Has previous claim - use chain cancellation pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  (given unclaim-v~a-~a)\n  (normally r-state-v~a-~a unclaim-v~a-~a state-unclaimed-v~a-~a)\n  (normally r-cancel-v~a-~a unclaim-v~a-~a (not state-claimed-v~a-~a))\n  (prefer r-cancel-v~a-~a r-state-v~a-~a)\n  (normally r-unclaimed-v~a-~a unclaim-v~a-~a (not claimed-~a))\n  (prefer r-unclaimed-v~a-~a r-chain-v~a-~a))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          prev-claim-ver task new-ver task prev-claim-ver task
                          prev-claim-ver task prev-claim-ver task
                          new-ver task new-ver task task
                          new-ver task prev-claim-ver task)
                  ;; No previous claim
                  (format "\n(claims agent:~a\n  :at ~s\n  (given unclaim-v~a-~a)\n  (normally r-state-v~a-~a unclaim-v~a-~a state-unclaimed-v~a-~a)\n  (normally r-unclaimed-v~a-~a unclaim-v~a-~a (not claimed-~a)))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))
              ;; DFL format
              (if prev-claim-ver
                  ;; Has previous claim - use chain cancellation pattern
                  (format "\n# Unclaimed by ~a at ~a\n>> unclaim_v~a_~a\nr_state_v~a_~a: unclaim_v~a_~a => state_unclaimed_v~a_~a\nr_cancel_v~a_~a: unclaim_v~a_~a => ~state_claimed_v~a_~a\nr_cancel_v~a_~a > r_state_v~a_~a\nr_unclaimed_v~a_~a: unclaim_v~a_~a => ~claimed_~a\nr_unclaimed_v~a_~a > r_chain_v~a_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          prev-claim-ver task new-ver task prev-claim-ver task
                          prev-claim-ver task prev-claim-ver task
                          new-ver task new-ver task task
                          new-ver task prev-claim-ver task)
                  ;; No previous claim
                  (format "\n# Unclaimed by ~a at ~a\n>> unclaim_v~a_~a\nr_state_v~a_~a: unclaim_v~a_~a => state_unclaimed_v~a_~a\nr_unclaimed_v~a_~a: unclaim_v~a_~a => ~claimed_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))))
        (display-to-file new-content file #:exists 'append)
        (if (eq? fmt 'spl)
            (begin
              (printf "Added: (claims agent:~a :at ~s ...)~n" agent timestamp)
              (printf "  (given unclaim-v~a-~a)~n" new-ver task)
              (printf "  (normally r-state-v~a-~a unclaim-v~a-~a state-unclaimed-v~a-~a)~n" new-ver task new-ver task new-ver task)
              (when prev-claim-ver
                (printf "  (normally r-cancel-v~a-~a unclaim-v~a-~a (not state-claimed-v~a-~a))~n" prev-claim-ver task new-ver task prev-claim-ver task)
                (printf "  (prefer r-cancel-v~a-~a r-state-v~a-~a)~n" prev-claim-ver task prev-claim-ver task))
              (printf "  (normally r-unclaimed-v~a-~a unclaim-v~a-~a (not claimed-~a))~n" new-ver task new-ver task task)
              (when prev-claim-ver
                (printf "  (prefer r-unclaimed-v~a-~a r-chain-v~a-~a)~n" new-ver task prev-claim-ver task)))
            (begin
              (printf "Added: >> unclaim_v~a_~a  (by ~a at ~a)~n" new-ver task agent timestamp)
              (printf "  r_state_v~a_~a: unclaim_v~a_~a => state_unclaimed_v~a_~a~n" new-ver task new-ver task new-ver task)
              (when prev-claim-ver
                (printf "  r_cancel_v~a_~a: unclaim_v~a_~a => ~state_claimed_v~a_~a~n" prev-claim-ver task new-ver task prev-claim-ver task)
                (printf "  r_cancel_v~a_~a > r_state_v~a_~a~n" prev-claim-ver task prev-claim-ver task))
              (printf "  r_unclaimed_v~a_~a: unclaim_v~a_~a => ~claimed_~a~n" new-ver task new-ver task task)
              (when prev-claim-ver
                (printf "  r_unclaimed_v~a_~a > r_chain_v~a_~a~n" new-ver task prev-claim-ver task))))
        (newline)
        (cmd-next file)])]))

(define (cmd-unblock file task-raw agent)
  "Add versioned unblock using chain cancellation pattern.
   Uses state intermediates to avoid weak teammate problem in defeasible logic.
   Pattern:
   - r-state-vN: unblock-vN => state-unblocked-vN
   - r-cancel-vM: unblock-vN => (not state-blocked-vM) (cancels previous block state)
   - prefer r-cancel-vM r-state-vM (cancel beats state rule)
   - r-unblocked-vN: unblock-vN => (not blocked)
   - prefer r-unblocked-vN r-chain-vM (unblocked beats previous chain rule)"
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Detect format (SPL for remote, detect from extension for local)
  (define fmt (if is-remote? 'spl (detect-format file)))
  ;; Strip task prefix if provided (handles both task_ and task-)
  (define task (strip-task-prefix task-raw fmt))
  ;; Use format-appropriate literals for lookup
  (define blocked-literal (format-literal "blocked" task fmt))

  ;; Check current state and find all versions
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (max-ver last-action block-versions unblock-versions)
    (find-block-versions conclusions task fmt))
  (define new-ver (add1 max-ver))

  (define is-blocked?
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) blocked-literal)))
           conclusions))

  ;; Find the most recent block version (if any)
  (define prev-block-ver (if (null? block-versions) #f (apply max block-versions)))

  (cond
    [(eq? last-action 'unblock)
     (printf "Task '~a' is already unblocked (v~a).~n" task max-ver)
     (newline)
     (cmd-next file)]
    [(and (not is-blocked?) (= max-ver 0))
     (printf "Task '~a' is not currently blocked.~n" task)
     (newline)
     (cmd-next file)]
    [else
     (define timestamp (format-iso-timestamp))
     (cond
       [is-remote?
        ;; Remote: sign and POST to /append
        (define token (extract-token-from-url file))
        (define priv-key (load-or-create-identity!))
        (define forms
          (if prev-block-ver
              ;; Has previous block - use chain cancellation pattern
              (list
               (format "(given unblock-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a unblock-v~a-~a state-unblocked-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-cancel-v~a-~a unblock-v~a-~a (not state-blocked-v~a-~a))" prev-block-ver task new-ver task prev-block-ver task)
               (format "(prefer r-cancel-v~a-~a r-state-v~a-~a)" prev-block-ver task prev-block-ver task)
               (format "(normally r-unblocked-v~a-~a unblock-v~a-~a (not blocked-~a))" new-ver task new-ver task task)
               (format "(prefer r-unblocked-v~a-~a r-chain-v~a-~a)" new-ver task prev-block-ver task))
              ;; No previous block (shouldn't happen in normal flow, but handle it)
              (list
               (format "(given unblock-v~a-~a)" new-ver task)
               (format "(normally r-state-v~a-~a unblock-v~a-~a state-unblocked-v~a-~a)" new-ver task new-ver task new-ver task)
               (format "(normally r-unblocked-v~a-~a unblock-v~a-~a (not blocked-~a))" new-ver task new-ver task task))))
        (with-handlers ([exn:fail? (lambda (e)
                                     (displayln (format "Error: ~a" (exn-message e)))
                                     (exit 1))])
          (append-to-remote token forms priv-key))
        (printf "Unblocked: ~a v~a~n" task new-ver)
        (newline)
        (cmd-next file)]
       [else
        ;; Local: append to file
        (define new-content
          (if (eq? fmt 'spl)
              ;; SPL format with claims wrapper
              (if prev-block-ver
                  ;; Has previous block - use chain cancellation pattern
                  (format "\n(claims agent:~a\n  :at ~s\n  (given unblock-v~a-~a)\n  (normally r-state-v~a-~a unblock-v~a-~a state-unblocked-v~a-~a)\n  (normally r-cancel-v~a-~a unblock-v~a-~a (not state-blocked-v~a-~a))\n  (prefer r-cancel-v~a-~a r-state-v~a-~a)\n  (normally r-unblocked-v~a-~a unblock-v~a-~a (not blocked-~a))\n  (prefer r-unblocked-v~a-~a r-chain-v~a-~a))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          prev-block-ver task new-ver task prev-block-ver task
                          prev-block-ver task prev-block-ver task
                          new-ver task new-ver task task
                          new-ver task prev-block-ver task)
                  ;; No previous block
                  (format "\n(claims agent:~a\n  :at ~s\n  (given unblock-v~a-~a)\n  (normally r-state-v~a-~a unblock-v~a-~a state-unblocked-v~a-~a)\n  (normally r-unblocked-v~a-~a unblock-v~a-~a (not blocked-~a)))\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))
              ;; DFL format
              (if prev-block-ver
                  ;; Has previous block - use chain cancellation pattern
                  (format "\n# Unblocked by ~a at ~a\n>> unblock_v~a_~a\nr_state_v~a_~a: unblock_v~a_~a => state_unblocked_v~a_~a\nr_cancel_v~a_~a: unblock_v~a_~a => ~state_blocked_v~a_~a\nr_cancel_v~a_~a > r_state_v~a_~a\nr_unblocked_v~a_~a: unblock_v~a_~a => ~blocked_~a\nr_unblocked_v~a_~a > r_chain_v~a_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          prev-block-ver task new-ver task prev-block-ver task
                          prev-block-ver task prev-block-ver task
                          new-ver task new-ver task task
                          new-ver task prev-block-ver task)
                  ;; No previous block
                  (format "\n# Unblocked by ~a at ~a\n>> unblock_v~a_~a\nr_state_v~a_~a: unblock_v~a_~a => state_unblocked_v~a_~a\nr_unblocked_v~a_~a: unblock_v~a_~a => ~blocked_~a\n"
                          agent timestamp
                          new-ver task
                          new-ver task new-ver task new-ver task
                          new-ver task new-ver task task))))
        (display-to-file new-content file #:exists 'append)
        (if (eq? fmt 'spl)
            (begin
              (printf "Added: (claims agent:~a :at ~s ...)~n" agent timestamp)
              (printf "  (given unblock-v~a-~a)~n" new-ver task)
              (printf "  (normally r-state-v~a-~a unblock-v~a-~a state-unblocked-v~a-~a)~n" new-ver task new-ver task new-ver task)
              (when prev-block-ver
                (printf "  (normally r-cancel-v~a-~a unblock-v~a-~a (not state-blocked-v~a-~a))~n" prev-block-ver task new-ver task prev-block-ver task)
                (printf "  (prefer r-cancel-v~a-~a r-state-v~a-~a)~n" prev-block-ver task prev-block-ver task))
              (printf "  (normally r-unblocked-v~a-~a unblock-v~a-~a (not blocked-~a))~n" new-ver task new-ver task task)
              (when prev-block-ver
                (printf "  (prefer r-unblocked-v~a-~a r-chain-v~a-~a)~n" new-ver task prev-block-ver task)))
            (begin
              (printf "Added: >> unblock_v~a_~a  (by ~a at ~a)~n" new-ver task agent timestamp)
              (printf "  r_state_v~a_~a: unblock_v~a_~a => state_unblocked_v~a_~a~n" new-ver task new-ver task new-ver task)
              (when prev-block-ver
                (printf "  r_cancel_v~a_~a: unblock_v~a_~a => ~state_blocked_v~a_~a~n" prev-block-ver task new-ver task prev-block-ver task)
                (printf "  r_cancel_v~a_~a > r_state_v~a_~a~n" prev-block-ver task prev-block-ver task))
              (printf "  r_unblocked_v~a_~a: unblock_v~a_~a => ~blocked_~a~n" new-ver task new-ver task task)
              (when prev-block-ver
                (printf "  r_unblocked_v~a_~a > r_chain_v~a_~a~n" new-ver task prev-block-ver task))))
        (newline)
        (cmd-next file)])]))

;; ============================================================================
;; Assert command - append discoveries with full DSL power
;; ============================================================================

(define (format-iso-timestamp)
  "Generate ISO8601 timestamp string"
  (define d (current-date))
  (format "~a-~a-~aT~a:~a:~aZ"
          (date-year d)
          (~a (date-month d) #:min-width 2 #:pad-string "0" #:align 'right)
          (~a (date-day d) #:min-width 2 #:pad-string "0" #:align 'right)
          (~a (date-hour d) #:min-width 2 #:pad-string "0" #:align 'right)
          (~a (date-minute d) #:min-width 2 #:pad-string "0" #:align 'right)
          (~a (date-second d) #:min-width 2 #:pad-string "0" #:align 'right)))

(define (cmd-assert file spl-content agent
                    #:task [task #f]
                    #:description [description #f]
                    #:justification [justification #f]
                    #:confidence [confidence #f]
                    #:source [source #f])
  "Assert a discovery (fact, rule, defeater, or superiority) wrapped in claims with metadata.
   Validates syntax before appending. Supports full SPL power."
  ;; Check if target is a URL or local file
  (define is-remote? (hence-run-url? file))
  ;; Generate timestamp
  (define timestamp (format-iso-timestamp))
  ;; Build optional metadata attributes
  (define note-attr (if (or description justification)
                        (format "\n  :note ~s" (or description justification))
                        ""))
  ;; Wrap content in claims with metadata
  (define wrapped-content
    (format "\n(claims agent:~a\n  :at ~s~a\n  ~a)\n"
            agent timestamp note-attr spl-content))

  (cond
    [is-remote?
     ;; Remote: validate locally then POST to /append
     (define token (extract-token-from-url file))
     ;; Fetch current log for validation
     (define current-forms (fetch-remote-log token))
     (define combined-spl (string-join (append current-forms (list wrapped-content)) "\n"))

     ;; Validate by parsing
     (with-handlers ([exn:fail?
                      (λ (e)
                        (displayln "Error: Invalid SPL syntax in discovery.")
                        (displayln (exn-message e))
                        (newline)
                        (displayln "Your input was:")
                        (displayln spl-content)
                        (exit 1))])
       (define-values (ast errors) (lang:parse-spl-string combined-spl))
       (unless (null? errors)
         (error 'cmd-assert "Parse errors: ~a" errors)))

     ;; Validation passed - POST to /append
     (define priv-key (load-or-create-identity!))
     (with-handlers ([exn:fail? (lambda (e)
                                  (displayln (format "Error: ~a" (exn-message e)))
                                  (exit 1))])
       (append-to-remote token (list wrapped-content) priv-key))
     (printf "Added: ~a~n" wrapped-content)
     (newline)
     (cmd-next file)]
    [else
     ;; Local file handling
     ;; Build content to append wrapped in claims
     (define new-content wrapped-content)

     ;; Validate by attempting to parse the combined content
     (define temp-file (make-temporary-file "hence-validate-~a.spl"))
     (define original-content (file->string file))
     (display-to-file (string-append original-content new-content) temp-file #:exists 'replace)

     (with-handlers ([exn:fail?
                      (λ (e)
                        (delete-file temp-file)
                        (displayln "Error: Invalid SPL syntax in discovery.")
                        (displayln (exn-message e))
                        (newline)
                        (displayln "Your input was:")
                        (displayln spl-content)
                        (exit 1))])
       ;; Try to parse - will throw if invalid
       (load-and-reason temp-file)
       (delete-file temp-file)

       ;; Validation passed - append to actual file
       (display-to-file new-content file #:exists 'append)
       (printf "Added: (claims agent:~a :at ~s ...)~n" agent timestamp)
       (printf "  ~a~n" spl-content)
       (newline)

       ;; Show what conclusions this affected
       (define-values (theory conclusions _fmt) (load-and-reason file))
       (displayln "New conclusions from this discovery:")
       (define new-conclusions
         (for/list ([c conclusions]
                    #:when (and (conclusion-positive? c)
                                (let ([lit-str (literal->string (conclusion-literal c))])
                                  (or (string-contains? spl-content lit-str)
                                      (and (not (conclusion-definite? c))
                                           ;; Show defeasible conclusions that might be new
                                           (not (string-prefix? lit-str "task_"))
                                           (not (string-prefix? lit-str "agent_"))
                                           (not (string-prefix? lit-str "no_deps_")))))))
           (format "  +~a ~a"
                   (if (conclusion-definite? c) "D" "d")
                   (literal->string (conclusion-literal c)))))
       (if (null? new-conclusions)
           (displayln "  (discovery recorded but no new conclusions triggered)")
           (for-each displayln (remove-duplicates new-conclusions)))
       (newline)
       (cmd-next file))]))

(define (cmd-assert-json file spl-content agent
                         #:task [task #f]
                         #:description [description #f]
                         #:justification [justification #f]
                         #:confidence [confidence #f]
                         #:source [source #f])
  "JSON variant of assert command"
  (define timestamp (format-iso-timestamp))

  ;; Build optional metadata attributes
  (define note-attr (if (or description justification)
                        (format "\n  :note ~s" (or description justification))
                        ""))

  ;; Build content to append wrapped in claims
  (define new-content
    (format "\n(claims agent:~a\n  :at ~s~a\n  ~a)\n"
            agent timestamp note-attr spl-content))

  (define temp-file (make-temporary-file "hence-validate-~a.spl"))
  (define original-content (file->string file))
  (display-to-file (string-append original-content new-content) temp-file #:exists 'replace)

  (with-handlers ([exn:fail?
                   (λ (e)
                     (delete-file temp-file)
                     (displayln (jsexpr->string
                                 (hasheq 'error "Invalid SPL syntax"
                                         'message (exn-message e)
                                         'input spl-content)))
                     (exit 1))])
    (load-and-reason temp-file)
    (delete-file temp-file)
    (display-to-file new-content file #:exists 'append)
    (displayln (jsexpr->string
                (hasheq 'timestamp timestamp
                        'agent agent
                        'task task
                        'content spl-content
                        'status "recorded")))))

(define (display-superiority-warning theory conclusions literal-str)
  "Display warning if an assignment is superseded by superiority"
  (let ([defeats (check-superiority-defeat theory conclusions literal-str)])
    (unless (null? defeats)
      (newline)
      (displayln "═══ SUPERIORITY WARNING ═══")
      (displayln "⚠ This assignment is SUPERSEDED by a superior assignment:")
      (for ([defeat defeats])
        (let ([winner (first defeat)]
              [winner-rule (second defeat)]
              [this-rule (third defeat)])
          (printf "  • ~a wins via superiority relation: ~a > ~a~n"
                  winner winner-rule this-rule)))
      (displayln "")
      (displayln "The assign command will NOT show this assignment."))))

(define (cmd-explain file literal-str #:format [fmt 'human])
  "Explain why a literal was concluded - uses query/explain module"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define target (simple-literal literal-str))

  ;; Check if literal is positively concluded (+D or +d)
  (define positive-conclusion
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (if positive-conclusion
      ;; Use the query/explain module for explanation
      (let ([expl (qexplain:explain theory target)])
        (if expl
            ;; Successfully got explanation from query module
            (case fmt
              [(json)
               (displayln (jsexpr->string
                           (hasheq 'literal literal-str
                                   'status "provable"
                                   'sources (for/list ([s (set->list (qexplain:explanation-sources expl))])
                                              (format "~a" s))
                                   'derivation (derivation-node->jsexpr (qexplain:explanation-derivation expl)))))]
              [else
               (display (qexplain:explanation->text expl))
               (display-superiority-warning theory conclusions literal-str)])
            ;; Fallback: generate explanation manually for positive conclusion
            (let* ([type (conclusion-conclusion-type positive-conclusion)]
                   [rules-for-lit (theory-rules-for-literal theory target)])
              (case fmt
                [(json)
                 (displayln (jsexpr->string
                             (hasheq 'literal literal-str
                                     'status "provable"
                                     'type (if (eq? type CONCLUSION-DEFINITE-PROVABLE) "definite" "defeasible")
                                     'rules (for/list ([rule rules-for-lit])
                                              (hasheq 'label (rule-label rule)
                                                      'rule (rule->string rule))))))]
                [else
                 (displayln "═══ CONCLUSION ═══")
                 (printf "Conclusion: \"~a\"~n" literal-str)
                 (printf "Status: ~a~n"
                         (if (eq? type CONCLUSION-DEFINITE-PROVABLE)
                             "Definitely Provable (+D)"
                             "Defeasibly Provable (+d)"))
                 (newline)
                 (displayln "═══ DERIVATION ═══")
                 (for ([rule rules-for-lit])
                   (let ([body-ok?
                          (andmap (λ (lit)
                                    (findf (λ (c)
                                             (and (conclusion-positive? c)
                                                  (equal? (literal->string (conclusion-literal c))
                                                          (literal->string lit))))
                                           conclusions))
                                  (rule-body rule))])
                     (when body-ok?
                       (printf "  Via rule ~a: ~a~n" (rule-label rule) (rule->string rule))
                       ;; Show annotations if present
                       (let ([annots (safe-get-annotations rule)])
                         (when (not (safe-annotations-empty? annots))
                           (let ([desc (safe-annotations-description annots)]
                                 [source (safe-annotations-source annots)]
                                 [conf (safe-annotations-confidence annots)]
                                 [just (safe-annotations-justification annots)])
                             (when desc (printf "    Description: ~a~n" desc))
                             (when source (printf "    Source: ~a~n" source))
                             (when conf (printf "    Confidence: ~a~n" conf))
                             (when just (printf "    Justification: ~a~n" just)))))
                       (unless (null? (rule-body rule))
                         (displayln "  Prerequisites:")
                         (for ([lit (rule-body rule)])
                           (printf "    ✓ ~a~n" (literal->string lit)))))))
                 (display-superiority-warning theory conclusions literal-str)]))))
      ;; Literal not positively concluded
      (case fmt
        [(json)
         (displayln (jsexpr->string
                     (hasheq 'literal literal-str
                             'status "not_concluded"
                             'message "Use 'hence why-not' to see why.")))]
        [else
         (displayln "═══════════════════════════════════════════════════════════════")
         (printf "Explanation: ~a~n" literal-str)
         (displayln "═══════════════════════════════════════════════════════════════")
         (newline)
         (printf "~a is NOT concluded. Use 'hence why-not' to see why.~n" literal-str)])))

;; Helper to convert derivation node to JSON
(define (derivation-node->jsexpr node)
  (if (not node)
      'null
      (hasheq 'literal (let ([lit (qexplain:derivation-node-literal node)])
                         (if (literal? lit) (literal->string lit) (format "~a" lit)))
              'rule (format "~a" (qexplain:derivation-node-rule node))
              'source (format "~a" (qexplain:derivation-node-source node))
              'premises (for/list ([p (qexplain:derivation-node-premises node)])
                          (derivation-node->jsexpr p)))))

;; =============================================================================
;; DESCRIBE COMMAND: Show rule definition and all meta/annotations
;; =============================================================================

;; Helper to get meta statements from AST for a given label
(define (get-ast-meta-for-label file label-str)
  "Parse file and find meta statement for given label, returns hash or #f"
  (define file-fmt (detect-format file))
  (if (eq? file-fmt 'spl)
      (let-values ([(ast errors) (lang:parse-spl-file file)])
        (if (null? errors)
            (let* ([statements (lang:ast-theory-get-statements ast)]
                   [meta-stmts (filter lang:ast-meta-stmt? statements)]
                   [matching (findf (λ (m) (equal? (lang:ast-meta-stmt-label m) label-str))
                                    meta-stmts)])
              (if matching
                  ;; Convert properties list to hash (properties are cons pairs: (key . value))
                  ;; Use symbols as keys for JSON compatibility
                  (let ([props (lang:ast-meta-stmt-properties matching)])
                    (for/hash ([p props])
                      (values (if (symbol? (car p)) (car p) (string->symbol (car p)))
                              (cdr p))))
                  #f))
            #f))
      #f))

;; Helper to describe a single label (returns hash for JSON or displays for human)
(define (describe-one-label theory conclusions file label-str ast-meta-cache file-fmt)
  "Describe a single rule, fact, or literal. Returns a hash with the result."
  ;; Choose format function based on file type
  (define format-rule (if (eq? file-fmt 'spl) rule->spl-string rule->string))

  ;; Find rules with matching label (non-facts)
  (define matching-rules
    (filter (λ (r) (and (equal? (rule-label r) label-str)
                        (not (eq? (rule-rule-type r) RULE-TYPE-FACT))))
            (theory-all-rules theory)))

  ;; Find facts with matching head literal
  (define matching-facts
    (filter (λ (r) (and (eq? (rule-rule-type r) RULE-TYPE-FACT)
                        (not (null? (rule-head r)))
                        (equal? (literal->string (first (rule-head r))) label-str)))
            (theory-all-rules theory)))

  ;; Check if this is a concluded literal (derived through rules)
  (define concluded-literal
    (findf (λ (c) (equal? (literal->string (conclusion-literal c)) label-str))
           conclusions))

  ;; Find rules that conclude this literal (for derived literals)
  (define rules-concluding-literal
    (if (and (null? matching-rules) (null? matching-facts) concluded-literal)
        (filter (λ (r) (and (not (eq? (rule-rule-type r) RULE-TYPE-FACT))
                            (not (null? (rule-head r)))
                            (equal? (literal->string (first (rule-head r))) label-str)))
                (theory-all-rules theory))
        '()))

  ;; Determine what we found (priority: rule label > fact > literal)
  (define found-type
    (cond
      [(not (null? matching-rules)) 'rule]
      [(not (null? matching-facts)) 'fact]
      [(not (null? rules-concluding-literal)) 'literal]
      [concluded-literal 'literal]
      [else #f]))

  (define matches
    (cond
      [(eq? found-type 'rule) matching-rules]
      [(eq? found-type 'fact) matching-facts]
      [(eq? found-type 'literal) rules-concluding-literal]
      [else '()]))

  ;; Get meta from AST (use cache if available)
  (define ast-meta
    (if ast-meta-cache
        (hash-ref ast-meta-cache label-str #f)
        (get-ast-meta-for-label file label-str)))

  ;; Merge rule annotations with AST meta
  (define (get-combined-meta rule)
    (define rule-annots (annotations->hash (get-rule-annotations rule)))
    (if ast-meta
        (hash-union ast-meta rule-annots #:combine (λ (a _b) a))
        rule-annots))

  ;; Build result hash
  (cond
    ;; Rule or fact with definitions
    [(and found-type (not (null? matches)))
     (hasheq 'label label-str
             'type (symbol->string found-type)
             (if (eq? found-type 'rule) 'rules
                 (if (eq? found-type 'fact) 'facts 'derivations))
             (for/list ([item matches])
               (hasheq 'definition (format-rule item)
                       'meta (get-combined-meta item))))]
    ;; Literal with just meta (no specific rule found)
    [ast-meta
     (hasheq 'label label-str
             'type "literal"
             'meta ast-meta)]
    ;; Not found
    [else
     (hasheq 'label label-str
             'error "Not found")]))

;; Build AST meta cache for all labels in one pass
(define (build-ast-meta-cache file)
  "Parse file once and return hash of label -> meta hash"
  (define (extract-meta-from-ast ast)
    (let* ([statements (lang:ast-theory-get-statements ast)]
           [meta-stmts (filter lang:ast-meta-stmt? statements)])
      (for/hash ([m meta-stmts])
        (values (lang:ast-meta-stmt-label m)
                (for/hash ([p (lang:ast-meta-stmt-properties m)])
                  (values (if (symbol? (car p)) (car p) (string->symbol (car p)))
                          (cdr p)))))))
  (cond
    ;; Remote URL - fetch forms and parse as SPL
    [(hence-run-url? file)
     (define token (extract-token-from-url file))
     (if token
         (let* ([forms (fetch-remote-log token)]
                [combined-spl (string-join forms "\n")])
           (define-values (ast errors) (lang:parse-spl-string combined-spl))
           (if (null? errors)
               (extract-meta-from-ast ast)
               (hash)))
         (hash))]
    ;; Local SPL file
    [(eq? (detect-format file) 'spl)
     (let-values ([(ast errors) (lang:parse-spl-file file)])
       (if (null? errors)
           (extract-meta-from-ast ast)
           (hash)))]
    ;; DFL files don't have meta
    [else (hash)]))

(define (cmd-describe file labels #:format [fmt 'human])
  "Describe rules, facts, or literals - show definitions and all meta/annotations"
  ;; Load theory once
  (define-values (theory conclusions file-fmt) (load-and-reason file))

  ;; Build meta cache once
  (define ast-meta-cache (build-ast-meta-cache file))

  ;; Helper to display meta hash
  (define (display-meta meta)
    (if (hash-empty? meta)
        (displayln "Meta: (none)")
        (begin
          (displayln "Meta:")
          (let ([desc (hash-ref meta 'description #f)]
                [source (hash-ref meta 'source #f)]
                [conf (hash-ref meta 'confidence #f)]
                [just (hash-ref meta 'justification #f)]
                [accept (hash-ref meta 'acceptance #f)])
            (when desc (printf "  description: ~a~n" desc))
            (when source (printf "  source: ~a~n" source))
            (when conf (printf "  confidence: ~a~n" conf))
            (when just (printf "  justification: ~a~n" just))
            (when accept (printf "  acceptance: ~a~n" accept)))
          (for ([(k v) (in-hash meta)])
            (unless (member k '(description source confidence justification acceptance))
              (printf "  ~a: ~a~n" k v))))))

  ;; Helper to display one result (human format)
  (define (display-one-result result)
    (define label-str (hash-ref result 'label))
    (define found-type (hash-ref result 'type #f))
    (define error (hash-ref result 'error #f))

    (when error
      (printf "~a: not found~n~n" label-str)
      (void))

    (unless error
      (define type-label
        (cond
          [(equal? found-type "rule") "Label"]
          [(equal? found-type "fact") "Fact"]
          [else "Literal"]))
      (printf "~a: ~a~n" type-label label-str)
      (newline)

      (define items
        (or (hash-ref result 'rules #f)
            (hash-ref result 'facts #f)
            (hash-ref result 'derivations #f)))

      (cond
        [items
         (for ([item items])
           (printf "~a: ~a~n"
                   (cond
                     [(equal? found-type "rule") "Rule"]
                     [(equal? found-type "fact") "Definition"]
                     [else "Derived by"])
                   (hash-ref item 'definition))
           (newline)
           (display-meta (hash-ref item 'meta (hash))))]
        [(hash-ref result 'meta #f)
         (display-meta (hash-ref result 'meta))]
        [else
         (displayln "Meta: (none)")])))

  ;; Process all labels
  (define results
    (for/list ([label labels])
      (describe-one-label theory conclusions file label ast-meta-cache file-fmt)))

  ;; Output
  (case fmt
    [(json)
     (if (= (length labels) 1)
         (displayln (jsexpr->string (first results)))
         (displayln (jsexpr->string results)))]
    [else
     (for ([result results]
           [i (in-naturals)])
       (when (> i 0) (displayln "---") (newline))
       (display-one-result result))]))

;; =============================================================================
;; ENHANCED WHY-NOT: DL(∂) Proof Condition Analysis
;; =============================================================================
;; Based on Maher (2024) "Which are the True Defeasible Logics?"
;;
;; To prove +∂ q, we need:
;;   (1) +Δ q (definitely provable), OR
;;   (2) All of:
;;       (a) -Δ ¬q (negation not definitely provable)
;;       (b) Exists applicable rule for q (body satisfied)
;;       (c) All competing rules for ¬q are defeated

;; Result of checking a single proof condition
(struct condition-result (name passed? details) #:transparent)

;; Information about a rule's applicability
(struct rule-status (rule applicable? missing-literals) #:transparent)

;; Information about a competing rule
(struct competitor-status (rule applicable? defeated? defeating-rule) #:transparent)

;; Check if literal is definitely provable (+Δ)
(define (check-definite-provable conclusions lit-str)
  (define found
    (findf (λ (c)
             (and (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
                  (equal? (literal->string (conclusion-literal c)) lit-str)))
           conclusions))
  (condition-result
   "Definitely provable (+Δ)"
   (and found #t)
   (if found "Proved via strict rules/facts" "Not definitely provable")))

;; Check if negation is NOT definitely provable (-Δ ¬q)
(define (check-negation-not-definite conclusions lit-str)
  (define neg-str (string-append "¬" lit-str))
  (define neg-definite
    (findf (λ (c)
             (and (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
                  (equal? (literal->string (conclusion-literal c)) neg-str)))
           conclusions))
  (condition-result
   "Negation not definitely provable (-Δ ¬q)"
   (not neg-definite)
   (if neg-definite
       (format "BLOCKED: ¬~a is definitely provable" lit-str)
       (format "No strict rule derives ¬~a" lit-str))))

;; Check if a literal is positively concluded
(define (literal-concluded? conclusions lit-str)
  (findf (λ (c)
           (and (conclusion-positive? c)
                (equal? (literal->string (conclusion-literal c)) lit-str)))
         conclusions))

;; Get applicable rules for a literal (with status of each)
(define (get-rules-status theory conclusions target)
  (define rules (theory-rules-for-literal theory target))
  (for/list ([rule rules])
    (define body-lits (rule-body rule))
    (define missing
      (filter (λ (lit)
                (not (literal-concluded? conclusions (literal->string lit))))
              body-lits))
    (rule-status rule (null? missing) missing)))

;; Check if applicable rule exists
(define (check-applicable-rule-exists theory conclusions target lit-str)
  (define statuses (get-rules-status theory conclusions target))
  (define applicable (filter rule-status-applicable? statuses))
  (condition-result
   "Applicable rule exists"
   (not (null? applicable))
   (cond
     [(null? statuses) (format "No rules conclude ~a" lit-str)]
     [(null? applicable) "Rules exist but none are applicable (missing prerequisites)"]
     [else (format "~a applicable rule(s)" (length applicable))])))

;; Parse superiority string to extract superior and inferior labels
(define (parse-superiority-string s)
  ;; superiority->string returns "r1 > r2"
  (define parts (string-split (superiority->string s) " > "))
  (if (= (length parts) 2)
      (list (first parts) (second parts))
      '()))

;; Check if a rule is defeated by superiority
(define (rule-defeated-by? theory conclusions target-rules competitor superiorities)
  ;; A competitor is defeated if there's a superior applicable rule for target
  (define comp-label (rule-label competitor))
  (define dominated-by
    (for/first ([tr target-rules]
                #:when (rule-status-applicable? tr))
      (define tr-label (rule-label (rule-status-rule tr)))
      (define is-superior?
        (for/or ([sup superiorities])
          (define parts (parse-superiority-string sup))
          (and (= (length parts) 2)
               (equal? (first parts) tr-label)
               (equal? (second parts) comp-label))))
      (and is-superior? (rule-status-rule tr))))
  dominated-by)

;; Get competitor (¬q) rule statuses
(define (get-competitor-statuses theory conclusions target neg-target superiorities)
  (define target-rules (get-rules-status theory conclusions target))
  (define competitor-rules (theory-rules-for-literal theory neg-target))

  (for/list ([comp competitor-rules])
    (define body-lits (rule-body comp))
    (define missing
      (filter (λ (lit)
                (not (literal-concluded? conclusions (literal->string lit))))
              body-lits))
    (define applicable? (null? missing))
    (define defeating-rule
      (and applicable?
           (rule-defeated-by? theory conclusions target-rules comp superiorities)))
    (competitor-status comp applicable? (or (not applicable?) defeating-rule) defeating-rule)))

;; Check if all competitors are defeated
(define (check-all-competitors-defeated theory conclusions target neg-target lit-str)
  (define superiorities (theory-superiorities theory))
  (define statuses (get-competitor-statuses theory conclusions target neg-target superiorities))
  (define undefeated-applicable
    (filter (λ (s) (and (competitor-status-applicable? s)
                        (not (competitor-status-defeated? s))))
            statuses))
  (condition-result
   "All competing rules defeated"
   (null? undefeated-applicable)
   (if (null? undefeated-applicable)
       (if (null? statuses)
           (format "No rules conclude ¬~a" lit-str)
           "All competitors either not applicable or defeated")
       (format "~a undefeated competitor(s)" (length undefeated-applicable)))))

;; Display a single condition result with formatting
(define (display-condition num result [indent ""])
  (define status (if (condition-result-passed? result) "✓" "✗"))
  (printf "~a(~a) ~a: ~a~n" indent num (condition-result-name result) status)
  (printf "~a    ~a~n" indent (condition-result-details result)))

;; Display detailed rule status
(define (display-rule-details statuses conclusions [indent "    "])
  (for ([s statuses])
    (define rule (rule-status-rule s))
    (define label (rule-label rule))
    (define rule-str (rule->string rule))
    (if (rule-status-applicable? s)
        (printf "~a✓ ~a: ~a~n" indent label rule-str)
        (begin
          (printf "~a✗ ~a: ~a~n" indent label rule-str)
          (printf "~a  Missing:~n" indent)
          (for ([lit (rule-status-missing-literals s)])
            (printf "~a    • ~a~n" indent (literal->string lit)))))))

;; Display competitor analysis
(define (display-competitor-details statuses [indent "    "])
  (for ([s statuses])
    (define rule (competitor-status-rule s))
    (define label (rule-label rule))
    (define rule-str (rule->string rule))
    (cond
      [(not (competitor-status-applicable? s))
       (printf "~a○ ~a: ~a~n" indent label rule-str)
       (printf "~a  (not applicable - body unsatisfied)~n" indent)]
      [(competitor-status-defeated? s)
       (printf "~a✓ ~a: ~a~n" indent label rule-str)
       (define defeating (competitor-status-defeating-rule s))
       (if defeating
           (printf "~a  (defeated by ~a via superiority)~n" indent (rule-label defeating))
           (printf "~a  (defeated)~n" indent))]
      [else
       (printf "~a✗ ~a: ~a (UNDEFEATED)~n" indent label rule-str)
       ;; Show annotations for context
       (let ([annots (safe-get-annotations rule)])
         (when (not (safe-annotations-empty? annots))
           (let ([desc (safe-annotations-description annots)])
             (when desc (printf "~a  Description: ~a~n" indent desc)))))])))

;; Generate remediation suggestions
(define (generate-suggestions theory conclusions target neg-target lit-str)
  (define target-rules (get-rules-status theory conclusions target))
  (define superiorities (theory-superiorities theory))
  (define competitor-statuses
    (get-competitor-statuses theory conclusions target neg-target superiorities))

  (define suggestions '())

  ;; Suggestion 1: If no rules, need to assert as fact
  (when (null? target-rules)
    (set! suggestions (cons (format "Assert '~a' as a fact" lit-str) suggestions)))

  ;; Suggestion 2: If rules exist but not applicable, show what's missing
  (define missing-lits
    (remove-duplicates
     (apply append (map rule-status-missing-literals target-rules))
     #:key literal->string))
  (when (not (null? missing-lits))
    (for ([lit missing-lits])
      (set! suggestions
            (cons (format "Prove or assert '~a' to enable rule" (literal->string lit))
                  suggestions))))

  ;; Suggestion 3: If undefeated competitors, suggest adding superiority or defeating them
  (define undefeated
    (filter (λ (s) (and (competitor-status-applicable? s)
                        (not (competitor-status-defeated? s))))
            competitor-statuses))
  (when (not (null? undefeated))
    (for ([u undefeated])
      (define comp-label (rule-label (competitor-status-rule u)))
      ;; Find an applicable target rule to suggest superiority
      (define applicable-target
        (findf rule-status-applicable? target-rules))
      (when applicable-target
        (set! suggestions
              (cons (format "Add superiority: ~a > ~a"
                           (rule-label (rule-status-rule applicable-target))
                           comp-label)
                    suggestions)))
      ;; Suggest defeating the competitor's body
      (define comp-body (rule-body (competitor-status-rule u)))
      (for ([lit comp-body])
        (set! suggestions
              (cons (format "Defeat '~a' to block ~a" (literal->string lit) comp-label)
                    suggestions)))))

  (reverse suggestions))

;; Main enhanced why-not function
(define (cmd-why-not file literal-str #:format [fmt 'human])
  "Explain why a literal was NOT concluded - structured DL(∂) analysis"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define target (simple-literal literal-str))
  (define neg-target (negated-literal literal-str))

  ;; Also get query/why-not result for additional info
  (define qwhy-result (qwhy-not:why-not theory target))

  ;; Check if it's actually positively concluded
  (define positive-conclusion
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (case fmt
    [(json)
     ;; JSON output format
     (if positive-conclusion
         (displayln (jsexpr->string
                     (hasheq 'literal literal-str
                             'is_concluded #t
                             'status (if (eq? (conclusion-conclusion-type positive-conclusion)
                                              CONCLUSION-DEFINITE-PROVABLE) "+D" "+d")
                             'message "Use 'hence explain' to see the derivation.")))
         ;; Not concluded - compute conditions
         (let* ([cond1 (check-definite-provable conclusions literal-str)]
                [cond2 (check-negation-not-definite conclusions literal-str)]
                [cond3 (check-applicable-rule-exists theory conclusions target literal-str)]
                [cond4 (check-all-competitors-defeated theory conclusions target neg-target literal-str)]
                [rule-statuses (get-rules-status theory conclusions target)]
                [suggestions (generate-suggestions theory conclusions target neg-target literal-str)]
                [blocking-info (qwhy-not:why-not-result-blocked-by qwhy-result)])
           (displayln (jsexpr->string
                       (hasheq 'literal literal-str
                               'is_concluded #f
                               'conditions
                               (list (hasheq 'name "definitely_provable"
                                             'passed (condition-result-passed? cond1)
                                             'detail (condition-result-details cond1))
                                     (hasheq 'name "negation_not_definite"
                                             'passed (condition-result-passed? cond2)
                                             'detail (condition-result-details cond2))
                                     (hasheq 'name "applicable_rule_exists"
                                             'passed (condition-result-passed? cond3)
                                             'detail (condition-result-details cond3))
                                     (hasheq 'name "all_competitors_defeated"
                                             'passed (condition-result-passed? cond4)
                                             'detail (condition-result-details cond4)))
                               'failure_point
                               (cond
                                 [(not (condition-result-passed? cond2)) "negation_definitely_provable"]
                                 [(not (condition-result-passed? cond3)) "no_applicable_rule"]
                                 [(not (condition-result-passed? cond4)) "undefeated_competitor"]
                                 [else "unknown"])
                               'rules_status
                               (for/list ([rs rule-statuses])
                                 (hasheq 'label (rule-label (rule-status-rule rs))
                                         'applicable (rule-status-applicable? rs)
                                         'missing (for/list ([lit (rule-status-missing-literals rs)])
                                                    (literal->string lit))))
                               'suggestions suggestions
                               'blocking_conditions (length blocking-info))))))]

    [else
     ;; Human-readable output (original implementation)
     (displayln "═══════════════════════════════════════════════════════════════")
     (printf "Why not: ~a~n" literal-str)
     (displayln "═══════════════════════════════════════════════════════════════")
     (newline)

     (cond
       [positive-conclusion
        ;; Actually concluded - redirect to explain
        (printf "Actually, ~a IS concluded (~a).~n~n"
                literal-str
                (if (eq? (conclusion-conclusion-type positive-conclusion)
                         CONCLUSION-DEFINITE-PROVABLE) "+Δ" "+∂"))
        (displayln "Use 'hence explain' to see the derivation.")]

       [else
        ;; Not concluded - walk through proof conditions
        (printf "To prove +∂ ~a, these conditions must hold:~n~n" literal-str)

        ;; Pre-compute all conditions
        (let* ([cond1 (check-definite-provable conclusions literal-str)]
               [cond2 (check-negation-not-definite conclusions literal-str)]
               [cond3 (check-applicable-rule-exists theory conclusions target literal-str)]
               [cond4 (check-all-competitors-defeated theory conclusions target neg-target literal-str)]
               [rule-statuses (get-rules-status theory conclusions target)]
               [superiorities (theory-superiorities theory)]
               [comp-statuses (get-competitor-statuses theory conclusions target neg-target superiorities)])

          ;; Condition 1: Definite provability (provides alternate path)
          (display-condition 1 cond1)
          (newline)

          (cond
            [(condition-result-passed? cond1)
             ;; Shouldn't happen if we got here, but handle it
             (displayln "  (Condition 1 passed - should be concluded)")]

            [else
             ;; Check remaining conditions for defeasible proof
             (displayln "  → Checking defeasible proof path...")
             (newline)

             ;; Condition 2: Negation not definite
             (display-condition 2 cond2)
             (newline)

             (cond
               [(not (condition-result-passed? cond2))
                ;; Blocked by definite negation
                (displayln "")
                (displayln "═══ FAILURE POINT ═══")
                (printf "~a cannot be proved because ¬~a is definitely provable.~n"
                        literal-str literal-str)
                (displayln "This is a strict/logical block that cannot be defeated.")]

               [else
                ;; Condition 3: Applicable rule exists
                (display-condition 3 cond3)

                ;; Show rule details
                (unless (null? rule-statuses)
                  (newline)
                  (displayln "    Rules for this literal:")
                  (display-rule-details rule-statuses conclusions "      "))
                (newline)

                (cond
                  [(not (condition-result-passed? cond3))
                   ;; No applicable rule
                   (displayln "")
                   (displayln "═══ FAILURE POINT ═══")
                   (if (null? rule-statuses)
                       (printf "No rules can conclude ~a.~n" literal-str)
                       (printf "Rules exist but prerequisites are not satisfied.~n"))]

                  [else
                   ;; Condition 4: All competitors defeated
                   (display-condition 4 cond4)

                   ;; Show competitor details
                   (unless (null? comp-statuses)
                     (newline)
                     (displayln "    Competing rules (for ¬literal):")
                     (display-competitor-details comp-statuses "      "))
                   (newline)

                   (unless (condition-result-passed? cond4)
                     (displayln "")
                     (displayln "═══ FAILURE POINT ═══")
                     (displayln "An undefeated competing rule blocks this conclusion."))])])])

          ;; Generate and display suggestions
          (newline)
          (displayln "═══ SUGGESTIONS ═══")
          (let ([suggestions (generate-suggestions theory conclusions target neg-target literal-str)])
            (if (null? suggestions)
                (displayln "  (no automatic suggestions available)")
                (for ([s suggestions] [i (in-naturals 1)])
                  (printf "  ~a. ~a~n" i s)))))])]))

(define (cmd-trace file)
  "Show full reasoning trace with all derivations"
  (define-values (theory conclusions _fmt) (load-and-reason file))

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

(define (cmd-validate file #:format [fmt 'human] #:strict [strict? #f])
  "Validate plan syntax. By default, lenient mode for plans (undefined literals are warnings).
   Use #:strict #t for strict validation where all issues are errors."
  (define file-fmt (detect-format file))
  (with-handlers ([exn:fail? (λ (e)
                               (if (eq? fmt 'json)
                                   (displayln (jsexpr->string
                                               (hasheq 'valid #f
                                                       'file file
                                                       'format (symbol->string file-fmt)
                                                       'error (exn-message e))))
                                   (printf "Invalid: ~a~n" (exn-message e)))
                               (exit 1))])
    (define theory (parse-dfl-file file))

    ;; Use query/validate for comprehensive validation
    (define result (qvalidate:validate-theory theory file))

    (define all-errors (qvalidate:validation-result-errors result))
    (define all-warnings (qvalidate:validation-result-warnings result))

    ;; In lenient mode (default for plans), treat "undefined literal" errors as warnings
    ;; since plans are dynamic and completion facts are added at runtime.
    ;; Also suppress noisy warnings that aren't useful for basic plans.
    (define-values (errors warnings)
      (if strict?
          (values all-errors all-warnings)
          ;; Move undefined literal errors to warnings for lenient mode
          (let* ([undefined-literal-errors
                  (filter (λ (e)
                            (string-contains? (qvalidate:validation-error-message e)
                                              "used in rule body but never defined"))
                          all-errors)]
                 [other-errors
                  (filter (λ (e)
                            (not (string-contains? (qvalidate:validation-error-message e)
                                                   "used in rule body but never defined")))
                          all-errors)]
                 ;; Suppress "has no source annotation" warnings in lenient mode
                 ;; (claims wrappers are an advanced feature, not required for basic plans)
                 [filtered-warnings
                  (filter (λ (w)
                            (not (and (qvalidate:validation-warning? w)
                                      (string-contains? (qvalidate:validation-warning-message w)
                                                        "has no source annotation"))))
                          all-warnings)])
            (values other-errors
                    (append filtered-warnings
                            (map (λ (e) e)
                                 undefined-literal-errors))))))

    ;; Check for missing (meta plan ...) in strict mode
    (define missing-plan-meta?
      (and strict? (eq? file-fmt 'spl)
           (not (hash-ref (build-ast-meta-cache file) "plan" #f))))

    (define valid? (null? errors))

    (case fmt
      [(json)
       (define extra-warnings
         (if missing-plan-meta?
             (list (hasheq 'type "missing-meta" 'message "Missing (meta plan ...) block"))
             '()))
       (displayln (jsexpr->string
                   (hasheq 'valid valid?
                           'file file
                           'format (symbol->string file-fmt)
                           'strict strict?
                           'errors (length errors)
                           'warnings (+ (length warnings) (length extra-warnings))
                           'details
                           (hasheq 'errors (for/list ([e errors])
                                             (hasheq 'type (symbol->string (qvalidate:validation-error-type e))
                                                     'message (qvalidate:validation-error-message e)))
                                   'warnings (append
                                              (for/list ([w warnings])
                                                (if (qvalidate:validation-warning? w)
                                                    (hasheq 'type (symbol->string (qvalidate:validation-warning-type w))
                                                            'message (qvalidate:validation-warning-message w))
                                                    ;; Demoted error
                                                    (hasheq 'type (symbol->string (qvalidate:validation-error-type w))
                                                            'message (qvalidate:validation-error-message w))))
                                              extra-warnings)))))]
      [else
       (if valid?
           (printf "Valid ~a plan.~n" (if (eq? file-fmt 'spl) "SPL" "DFL"))
           (begin
             (printf "Invalid ~a plan:~n" (if (eq? file-fmt 'spl) "SPL" "DFL"))
             (for ([e errors])
               (printf "  ERROR: ~a~n" (qvalidate:validation-error-message e)))))
       (unless (null? warnings)
         (for ([w warnings])
           (define msg (if (qvalidate:validation-warning? w)
                           (qvalidate:validation-warning-message w)
                           (qvalidate:validation-error-message w)))
           ;; Rephrase "can never be derived" for lifecycle literals (completed-*, claimed-*, blocked-*)
           ;; These are expected future assertions from hence complete/claim/block commands
           (define rephrased
             (if (and (not strict?)
                      (string-contains? msg "can never be derived (body unsatisfiable)")
                      (or (regexp-match? #rx"'completed-" msg)
                          (regexp-match? #rx"'claimed-" msg)
                          (regexp-match? #rx"'blocked-" msg)))
                 (string-replace msg
                                 "can never be derived (body unsatisfiable)"
                                 "not yet asserted (will be set by hence complete/claim/block)")
                 msg))
           (printf "  WARNING: ~a~n" rephrased)))
       (when missing-plan-meta?
         (printf "  WARNING: Missing (meta plan ...) block~n"))])

    (unless valid?
      (exit 1))))

;; Helper: parse --assume arguments (handles comma-separated and multiple values)
(define (parse-assume-args args)
  "Parse assume arguments, supporting both comma-separated and space-separated values"
  (apply append
         (map (λ (arg)
                (string-split arg ","))
              args)))

;; Helper: safely extract hash from annotations (handles various annotation types)
(define (annotations->hash annots)
  "Convert annotations to hash, handling struct, hash, or AST forms"
  (cond
    [(hash? annots) annots]
    ;; annotations struct has entries at index 2
    [(and (struct? annots)
          (>= (vector-length (struct->vector annots)) 3))
     (let ([entries (vector-ref (struct->vector annots) 2)])
       (if (hash? entries) entries (hash)))]
    [else (hash)]))

(define (cmd-require file literal-str #:verbose [verbose? #f] #:assume [assume-strs '()])
  "Show what facts are needed for a literal to become provable (abductive reasoning)"
  (define theory (parse-dfl-file file))
  (define target (simple-literal literal-str))

  ;; Parse assumed facts
  (define assumed-literals (map simple-literal assume-strs))

  (displayln "═══════════════════════════════════════════════════════════════")
  (printf "Requirements for: ~a~n" literal-str)
  (when (not (null? assume-strs))
    (printf "Assuming: ~a~n" (string-join assume-strs ", ")))
  (displayln "═══════════════════════════════════════════════════════════════")
  (newline)

  ;; Check if already provable
  (define conclusions (reason theory))
  (define already-provable
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (if already-provable
      (printf "~a is already provable (~a). No additional facts needed.~n"
              literal-str
              (if (eq? (conclusion-conclusion-type already-provable)
                       CONCLUSION-DEFINITE-PROVABLE) "+D" "+d"))
      ;; Run abductive reasoning
      (let ([hypothesis-sets (abduce theory target)])
        (if (null? hypothesis-sets)
            (printf "No valid hypotheses found. ~a may not be derivable from any rule.~n" literal-str)
            (let* (;; Collect all fact sets for computing common facts
                   [all-fact-sets (map hypothesis-set->literals hypothesis-sets)]
                   ;; Compute common facts (intersection of all paths)
                   [common-facts (if (= (length all-fact-sets) 1)
                                     (first all-fact-sets)  ; Single path - all facts are "common"
                                     (apply set-intersect (map list->set all-fact-sets)))]
                   [common-facts-list (if (set? common-facts)
                                          (set->list common-facts)
                                          common-facts)])
              (printf "To make ~a provable:~n~n" literal-str)
              (for ([hs hypothesis-sets]
                    [i (in-naturals 1)])
                (let* ([lits (hypothesis-set->literals hs)]
                       ;; Filter out assumed literals
                       [remaining-lits (filter (λ (l) (not (member l assume-strs)))
                                               lits)]
                       ;; Convert string literals to literal structs for API calls
                       [hyp-literals (map simple-literal lits)]
                       ;; Get rule provenance
                       [rules (trace-derivation-rules theory target hyp-literals)]
                       ;; Get defeaters for this path
                       [defeaters (find-transitive-defeaters theory target hyp-literals)])

                  ;; Display path header
                  (if (null? remaining-lits)
                      (printf "  Path ~a (no additional facts needed):~n" i)
                      (printf "  Path ~a (~a fact~a):~n" i (length remaining-lits)
                              (if (= 1 (length remaining-lits)) "" "s")))

                  ;; Display required facts
                  (for ([lit remaining-lits])
                    (printf "       >> ~a~n" lit))

                  ;; Display rule provenance
                  (when (not (null? rules))
                    (printf "     Via rules: ~a~n"
                            (string-join (map (λ (ri)
                                                (define label (rule-info-rule-label ri))
                                                ;; Annotate auto-generated labels (rNNN) with rule head for clarity
                                                (if (regexp-match? #rx"^r[0-9]+$" label)
                                                    (let ([head-lits (rule-head (rule-info-rule ri))])
                                                      (if (and (list? head-lits) (not (null? head-lits)))
                                                          (format "~a (>> ~a)" label
                                                                  (literal->string (first head-lits)))
                                                          label))
                                                    label))
                                              rules) ", "))
                    ;; Verbose: show annotations
                    (when verbose?
                      (for ([ri rules])
                        (let* ([rule (rule-info-rule ri)]
                               [annots (annotations->hash (get-rule-annotations rule))])
                          (when (not (hash-empty? annots))
                            (printf "       ~a:~n" (rule-info-rule-label ri))
                            (for ([(k v) (in-hash annots)])
                              (printf "         ~a: ~a~n" k v)))))))

                  ;; Display defeaters
                  (when (not (null? defeaters))
                    (printf "     Defeated by:~n")
                    (for ([d defeaters])
                      (if verbose?
                          ;; Verbose: show all annotations
                          (let ([annots (annotations->hash (defeater-info-annotations d))])
                            (printf "       - ~a" (literal->string (defeater-info-defeater-head d)))
                            (when (defeater-info-blocks-rule d)
                              (printf " (blocks ~a)" (defeater-info-blocks-rule d)))
                            (newline)
                            (when (not (hash-empty? annots))
                              (for ([(k v) (in-hash annots)])
                                (printf "           ~a: ~a~n" k v))))
                          ;; Normal: just show defeater
                          (begin
                            (printf "       - ~a" (literal->string (defeater-info-defeater-head d)))
                            (when (defeater-info-blocks-rule d)
                              (printf " (blocks ~a)" (defeater-info-blocks-rule d)))
                            (newline)))))

                  (newline)))

              ;; Display common facts (only if multiple paths)
              (when (> (length hypothesis-sets) 1)
                (displayln "───────────────────────────────────────────────────────────────")
                (if (null? common-facts-list)
                    (displayln "Common to all paths: (none)")
                    (begin
                      (printf "Common to all paths: ~a~n"
                              (string-join common-facts-list ", "))))))))))

(define (cmd-require-json file literal-str #:assume [assume-strs '()])
  "Show requirements as JSON for LLM consumption"
  (define theory (parse-dfl-file file))
  (define target (simple-literal literal-str))

  ;; Check if already provable
  (define conclusions (reason theory))
  (define already-provable
    (findf (λ (c)
             (and (conclusion-positive? c)
                  (equal? (literal->string (conclusion-literal c)) literal-str)))
           conclusions))

  (define result
    (if already-provable
        (hasheq 'goal literal-str
                'paths '()
                'common_facts '()
                'already_provable #t)
        ;; Run abductive reasoning
        (let ([hypothesis-sets (abduce theory target)])
          (if (null? hypothesis-sets)
              (hasheq 'goal literal-str
                      'paths '()
                      'common_facts '()
                      'already_provable #f
                      'error "No valid hypotheses found")
              (let* (;; Collect all fact sets
                     [all-fact-sets (map hypothesis-set->literals hypothesis-sets)]
                     ;; Compute common facts
                     [common-facts (if (= (length all-fact-sets) 1)
                                       '()  ; Single path - no "common" facts to show
                                       (set->list (apply set-intersect (map list->set all-fact-sets))))]
                     ;; Build paths
                     [paths
                      (for/list ([hs hypothesis-sets])
                        (let* ([lits (hypothesis-set->literals hs)]
                               [remaining-lits (filter (λ (l) (not (member l assume-strs))) lits)]
                               [hyp-literals (map simple-literal lits)]
                               [rules (trace-derivation-rules theory target hyp-literals)]
                               [defeaters (find-transitive-defeaters theory target hyp-literals)])
                          (hasheq 'facts remaining-lits
                                  'via_rules (map rule-info-rule-label rules)
                                  'defeated_by
                                  (for/list ([d defeaters])
                                    (hasheq 'defeater (literal->string (defeater-info-defeater-head d))
                                            'blocks (or (defeater-info-blocks-rule d) ""))))))])
                (hasheq 'goal literal-str
                        'paths paths
                        'common_facts common-facts
                        'already_provable #f))))))

  (displayln (jsexpr->string result)))

;; ============================================================================
;; What-If Command - Hypothetical reasoning
;; ============================================================================

(define (cmd-what-if file facts #:format [fmt 'human])
  "Show what would be concluded if hypothetical facts were added.
   facts: list of fact strings to add hypothetically"
  ;; Get original conclusions
  (define original-theory (parse-dfl-file file))
  (define original-conclusions (reason original-theory))

  ;; Create DFL content for hypothetical facts
  (define hyp-dfl
    (string-join
     (for/list ([fact-str facts]
                [i (in-naturals 1)])
       (format "hyp_~a: >> ~a" i fact-str))
     "\n"))

  ;; Parse hypothetical facts as a separate theory
  (define hyp-theory (parse-dfl hyp-dfl))

  ;; Combine the theories by adding each rule from hyp-theory
  (define combined-theory
    (for/fold ([t original-theory])
              ([r (theory-all-rules hyp-theory)])
      (theory-add-rule t r)))

  ;; Reason with combined theory
  (define new-conclusions (reason combined-theory))

  ;; Helper to check if conclusion is positive
  (define (positive-conclusion? c)
    (memq (conclusion-conclusion-type c)
          (list CONCLUSION-DEFINITE-PROVABLE CONCLUSION-DEFEASIBLE-PROVABLE)))

  ;; Get positive conclusions from each
  (define original-positive
    (filter positive-conclusion? original-conclusions))
  (define new-positive
    (filter positive-conclusion? new-conclusions))

  ;; Find positive conclusions in new that weren't positive in original
  (define original-positive-lits
    (map (λ (c) (literal->string (conclusion-literal c))) original-positive))
  (define new-only
    (filter (λ (c)
              (not (member (literal->string (conclusion-literal c)) original-positive-lits)))
            new-positive))

  (case fmt
    [(json) (cmd-what-if-json file facts original-conclusions new-conclusions new-only)]
    [else
     (displayln "═══════════════════════════════════════════════════════════════")
     (displayln "What-If Analysis")
     (displayln "═══════════════════════════════════════════════════════════════")
     (newline)

     (displayln "Hypothetical facts:")
     (for ([f facts])
       (printf "  + ~a~n" f))
     (newline)

     (displayln "───────────────────────────────────────────────────────────────")
     (displayln "NEW conclusions (would become derivable):")
     (if (null? new-only)
         (displayln "  (no new conclusions)")
         (for ([c new-only])
           (define lit-str (literal->string (conclusion-literal c)))
           (define type (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE) "+D" "+d"))
           (printf "  ~a ~a~n" type lit-str)))
     (newline)

     (displayln "───────────────────────────────────────────────────────────────")
     (printf "Summary: ~a original conclusions → ~a total conclusions (~a new)~n"
             (length original-conclusions)
             (length new-conclusions)
             (length new-only))]))

(define (cmd-what-if-json file facts original-conclusions new-conclusions new-only)
  "Output what-if analysis as JSON"
  (define result
    (hasheq 'file file
            'hypothetical_facts facts
            'original_count (length original-conclusions)
            'new_count (length new-conclusions)
            'new_conclusions
            (map (λ (c)
                   (hasheq 'literal (literal->string (conclusion-literal c))
                           'type (if (eq? (conclusion-conclusion-type c) CONCLUSION-DEFINITE-PROVABLE)
                                     "definite" "defeasible")))
                 new-only)))
  (displayln (jsexpr->string result)))

;; ============================================================================
;; JSON output helpers
;; ============================================================================

(define (conclusions->json conclusions)
  "Convert conclusions to JSON-friendly structure"
  (define-values (definite defeasible) (partition-conclusions conclusions))
  (hasheq 'definite (map (λ (c) (literal->string (conclusion-literal c))) definite)
          'defeasible (map (λ (c) (literal->string (conclusion-literal c))) defeasible)))

(define (cmd-next-json file)
  "Show next actions as JSON"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define next (extract-next-actions theory conclusions))
  (define actions (map (λ (a) (literal->string (conclusion-literal a))) next))
  (displayln (jsexpr->string (hasheq 'next_actions actions))))

(define (cmd-status-json file)
  "Show all conclusions as JSON"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (displayln (jsexpr->string (conclusions->json conclusions))))

(define (cmd-assign-json file)
  "Show agent assignments as JSON (excludes completed tasks, filters by superiority)"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define assignments (extract-assignments conclusions))
  (define filtered-completed (filter-assignments-for-completed assignments conclusions))
  (define filtered (filter-assignments-by-superiority filtered-completed theory))
  (define assign-list (map (λ (a) (literal->string (conclusion-literal a))) filtered))
  (displayln (jsexpr->string (hasheq 'assignments assign-list))))

;; ============================================================================
;; Agent filtering
;; ============================================================================

(define (filter-by-agent conclusions agent-name)
  "Filter assignments to only those for the specified agent (supports both DFL underscore and SPL dash formats)"
  (filter (λ (c)
            (let ([name (literal->string (conclusion-literal c))])
              (or (string-contains? name (string-append "_" agent-name))
                  (string-contains? name (string-append "-" agent-name)))))
          conclusions))

(define (cmd-next-agent file agent)
  "Show next actions filtered by agent"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define next (extract-next-actions theory conclusions))
  (define filtered (filter-by-agent next agent))
  (printf "Next actions for ~a:~n" agent)
  (if (null? filtered)
      (displayln "  (no actions available)")
      (for ([a filtered] [i (in-naturals 1)])
        (printf "  ~a. ~a~n" i (literal->string (conclusion-literal a))))))

(define (cmd-assign-agent file agent)
  "Show agent assignments filtered by agent (excludes completed tasks, filters by superiority)"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define assignments (extract-assignments conclusions))
  (define filtered-completed (filter-assignments-for-completed assignments conclusions))
  (define filtered-superiority (filter-assignments-by-superiority filtered-completed theory))
  (define filtered (filter-by-agent filtered-superiority agent))
  (printf "Assignments for ~a:~n" agent)
  (if (null? filtered)
      (displayln "  (no assignments)")
      (for-each display-conclusion filtered)))

(define (cmd-next-agent-json file agent)
  "Show next actions for agent as JSON"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define next (extract-next-actions theory conclusions))
  (define filtered (filter-by-agent next agent))
  (define actions (map (λ (a) (literal->string (conclusion-literal a))) filtered))
  (displayln (jsexpr->string (hasheq 'agent agent 'next_actions actions))))

(define (cmd-assign-agent-json file agent)
  "Show agent assignments as JSON filtered by agent (excludes completed tasks, filters by superiority)"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define assignments (extract-assignments conclusions))
  (define filtered-completed (filter-assignments-for-completed assignments conclusions))
  (define filtered-superiority (filter-assignments-by-superiority filtered-completed theory))
  (define filtered (filter-by-agent filtered-superiority agent))
  (define assign-list (map (λ (a) (literal->string (conclusion-literal a))) filtered))
  (displayln (jsexpr->string (hasheq 'agent agent 'assignments assign-list))))

;; ============================================================================
;; Board (Kanban) view
;; ============================================================================

(define (extract-block-reasons theory)
  "Extract block reasons from defeater rule annotations (d_blocked_<task>)"
  (define reasons (make-hash))
  (for ([rule (theory-all-rules theory)]
        #:when (string-prefix? (rule-label rule) "d_blocked_"))
    (define task (substring (rule-label rule) 10))  ; Remove "d_blocked_" prefix
    (define annots (safe-get-annotations rule))
    (unless (safe-annotations-empty? annots)
      (define just (safe-annotations-justification annots))
      (define desc (safe-annotations-description annots))
      (hash-set! reasons task (or just desc "blocked"))))
  reasons)

(define (build-rule-graph theory)
  "Build a dependency graph: maps each conclusion to its direct prerequisites.
   Returns a hash: literal-string -> (list-of literal-strings)"
  (define graph (make-hash))
  (for ([rule (theory-all-rules theory)]
        #:when (not (eq? (rule-rule-type rule) RULE-TYPE-FACT)))
    (define head (rule-head rule))
    (define head-lit (if (list? head) (first head) head))
    (define head-str (literal->string head-lit))
    (define body (rule-body rule))
    (define body-lits (if (and (list? body) (not (null? body)) (list? (first body)))
                          (first body)
                          body))
    (define body-strs
      (for/list ([lit body-lits]
                 #:when (not (list? lit)))
        (literal->string lit)))
    ;; Merge with existing prerequisites (multiple rules can conclude same thing)
    (hash-update! graph head-str
                  (λ (existing) (remove-duplicates (append existing body-strs)))
                  '()))
  graph)

(define (trace-prerequisites graph start-literal visited)
  "Trace backwards through rule graph to find all transitive prerequisites.
   Returns a set of all reachable literal strings."
  (if (set-member? visited start-literal)
      visited
      (let* ([new-visited (set-add visited start-literal)]
             [direct-prereqs (hash-ref graph start-literal '())])
        (for/fold ([v new-visited])
                  ([prereq direct-prereqs])
          (trace-prerequisites graph prereq v)))))

(define (extract-task-dependencies theory)
  "Extract task dependencies by tracing the actual rule graph.
   For each task, finds all other tasks that must be completed (transitively)
   for this task to become ready. Only considers actual tasks (task_X or task-X facts)."
  (define graph (build-rule-graph theory))
  (define deps (make-hash))

  ;; Find all actual tasks (declared with task_ or task- facts)
  (define actual-tasks
    (remove-duplicates
     (filter (λ (x) x)
             (for/list ([rule (theory-all-rules theory)]
                        #:when (eq? (rule-rule-type rule) RULE-TYPE-FACT))
               (define head (rule-head rule))
               (define head-lit (if (list? head) (first head) head))
               (define head-str (literal->string head-lit))
               (cond
                 [(string-prefix? head-str "task_") (substring head-str 5)]
                 [(string-prefix? head-str "task-") (substring head-str 5)]
                 [else #f])))))

  ;; For each task, trace from ready_task to find completed_X dependencies
  (for ([task actual-tasks])
    (define ready-lit-underscore (format "ready_~a" task))
    (define ready-lit-hyphen (format "ready-~a" task))
    (define ready-lit (cond
                        [(hash-has-key? graph ready-lit-underscore) ready-lit-underscore]
                        [(hash-has-key? graph ready-lit-hyphen) ready-lit-hyphen]
                        [else #f]))
    (when ready-lit
      (define all-prereqs (trace-prerequisites graph ready-lit (set)))
      ;; Extract completed_X patterns, but only for actual tasks
      (define task-deps
        (for/list ([prereq (set->list all-prereqs)]
                   #:when (let ([dep-task (cond
                                            [(string-prefix? prereq "completed_")
                                             (substring prereq 10)]
                                            [(string-prefix? prereq "completed-")
                                             (substring prereq 10)]
                                            [else #f])])
                            (and dep-task (member dep-task actual-tasks))))
          (cond
            [(string-prefix? prereq "completed_") (substring prereq 10)]
            [(string-prefix? prereq "completed-") (substring prereq 10)])))
      (unless (null? task-deps)
        (hash-set! deps task (remove-duplicates task-deps)))))
  deps)

(define (extract-assignment-details theory)
  "Extract assignment justifications from assignment rule annotations"
  (define details (make-hash))
  (for ([rule (theory-all-rules theory)]
        #:when (not (eq? (rule-rule-type rule) RULE-TYPE-FACT)))
    (define head (rule-head rule))
    (define head-lit (if (list? head) (first head) head))
    (define head-str (literal->string head-lit))
    (when (string-prefix? head-str "assignTo_")
      (define parts (string-split (substring head-str 9) "_"))
      (when (>= (length parts) 2)
        (define task (string-join (drop-right parts 1) "_"))
        (define agent (last parts))
        (define annots (safe-get-annotations rule))
        (define info
          (if (safe-annotations-empty? annots)
              (hasheq 'task task 'agent agent)
              (let ([just (safe-annotations-justification annots)]
                    [desc (safe-annotations-description annots)])
                (hasheq 'task task
                        'agent agent
                        'justification (or just desc #f)))))
        ;; Store by task_agent key
        (hash-set! details (format "~a_~a" task agent) info))))
  details)

(define (categorize-tasks conclusions theory)
  "Categorize all tasks into kanban columns: backlog, ready, in-progress, blocked, done"
  (define all-tasks (extract-all-tasks conclusions))
  (define ready-conclusions (extract-ready-tasks conclusions))
  (define ready-tasks (remove-duplicates (map (λ (r) (extract-task-from-ready (conclusion-literal r))) ready-conclusions)))
  (define claimed-tasks (remove-duplicates (extract-claimed-tasks conclusions)))
  (define blocked-tasks (remove-duplicates (extract-blocked-tasks conclusions)))
  (define completed-tasks (remove-duplicates (extract-completed-tasks conclusions)))

  ;; Get assignments for ready tasks (filtered by superiority)
  (define assignments (extract-assignments conclusions))
  (define filtered-assign (filter-assignments-by-superiority assignments theory))
  (define assign-by-task (make-hash))
  (for ([a filtered-assign])
    (define task (extract-task-from-assignment (conclusion-literal a)))
    (define name (literal->string (conclusion-literal a)))
    ;; Extract agent from assignTo_task_agent or assign-task-agent
    (define agent (cond
                    [(string-prefix? name "assignTo_")
                     (let ([parts (string-split (substring name 9) "_")])
                       (if (>= (length parts) 2) (last parts) #f))]
                    [(string-prefix? name "assign-")
                     (let ([parts (string-split (substring name 7) "-")])
                       (if (>= (length parts) 2) (last parts) #f))]
                    [else #f]))
    (hash-set! assign-by-task task agent))

  ;; Categorize each task (priority: done > blocked > in-progress > ready > backlog)
  (define done '())
  (define blocked '())
  (define in-progress '())
  (define ready '())
  (define backlog '())

  (for ([task all-tasks])
    (cond
      [(member task completed-tasks)
       (set! done (cons task done))]
      [(member task blocked-tasks)
       (set! blocked (cons task blocked))]
      [(member task claimed-tasks)
       (set! in-progress (cons (cons task (hash-ref assign-by-task task #f)) in-progress))]
      [(member task ready-tasks)
       (set! ready (cons (cons task (hash-ref assign-by-task task #f)) ready))]
      [else
       (set! backlog (cons task backlog))]))

  (values (reverse backlog) (reverse ready) (reverse in-progress) (reverse blocked) (reverse done)))

(define (pad-string str width)
  "Pad string to width, truncating if necessary"
  (define s (if (> (string-length str) width)
                (string-append (substring str 0 (- width 2)) "..")
                str))
  (string-append s (make-string (max 0 (- width (string-length s))) #\space)))

(define (format-task-cell task-or-pair width)
  "Format a task for display in a cell"
  (if (pair? task-or-pair)
      (let ([task (car task-or-pair)]
            [agent (cdr task-or-pair)])
        (if agent
            (pad-string (format "~a @~a" task agent) width)
            (pad-string task width)))
      (pad-string task-or-pair width)))

(define (display-plan-header file)
  "Print plan title/status from (meta plan ...) if present"
  (define meta-cache (build-ast-meta-cache file))
  (define plan-meta (hash-ref meta-cache "plan" #f))
  (when plan-meta
    (define title (hash-ref plan-meta 'title #f))
    (define status (hash-ref plan-meta 'status #f))
    (when title
      (if status
          (printf "Plan: ~a [~a]~n" title status)
          (printf "Plan: ~a~n" title)))))

(define (cmd-board file)
  "Show kanban board view"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))
  (display-plan-header file)

  (define col-width 14)
  (define separator "─")

  ;; Header
  (displayln "┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐")
  (printf "│~a│~a│~a│~a│~a│~n"
          (pad-string "  BACKLOG" col-width)
          (pad-string "   READY" col-width)
          (pad-string " IN PROGRESS" col-width)
          (pad-string "  BLOCKED" col-width)
          (pad-string "    DONE" col-width))
  (displayln "├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤")

  ;; Find max rows
  (define max-rows (max 1 (length backlog) (length ready) (length in-progress) (length blocked) (length done)))

  ;; Print rows
  (for ([i (in-range max-rows)])
    (define b-task (if (< i (length backlog)) (list-ref backlog i) ""))
    (define r-task (if (< i (length ready)) (list-ref ready i) ""))
    (define p-task (if (< i (length in-progress)) (list-ref in-progress i) ""))
    (define k-task (if (< i (length blocked)) (list-ref blocked i) ""))
    (define d-task (if (< i (length done)) (list-ref done i) ""))
    (printf "│~a│~a│~a│~a│~a│~n"
            (format-task-cell b-task col-width)
            (format-task-cell r-task col-width)
            (format-task-cell p-task col-width)
            (format-task-cell k-task col-width)
            (format-task-cell d-task col-width)))

  (displayln "└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘")

  ;; Summary
  (newline)
  (printf "Tasks: ~a backlog, ~a ready, ~a in-progress, ~a blocked, ~a done~n"
          (length backlog) (length ready) (length in-progress) (length blocked) (length done)))

(define (cmd-board-tree file)
  "Show dependency tree view of tasks"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))
  (display-plan-header file)

  ;; Build status lookup
  (define status-map (make-hash))
  (for ([task done]) (hash-set! status-map task 'done))
  (for ([task blocked]) (hash-set! status-map task 'blocked))
  (for ([pair in-progress])
    (hash-set! status-map (car pair) (cons 'in-progress (cdr pair))))
  (for ([pair ready])
    (hash-set! status-map (car pair) (cons 'ready (cdr pair))))
  (for ([task backlog]) (hash-set! status-map task 'backlog))

  ;; Get dependencies: task -> list of tasks it depends on
  (define deps (extract-task-dependencies theory))

  ;; Build inverse: task -> list of tasks that depend on it
  (define dependents (make-hash))
  (for ([(task dep-list) deps])
    (for ([dep dep-list])
      (hash-update! dependents dep (λ (lst) (cons task lst)) '())))

  ;; All tasks
  (define all-tasks (extract-all-tasks conclusions))

  ;; Root tasks: tasks with no dependencies (or only completed dependencies)
  (define root-tasks
    (filter (λ (task)
              (define task-deps (hash-ref deps task '()))
              (or (null? task-deps)
                  (andmap (λ (d) (eq? (hash-ref status-map d #f) 'done)) task-deps)))
            all-tasks))

  ;; Format status indicator
  (define (format-status task)
    (define st (hash-ref status-map task 'backlog))
    (cond
      [(eq? st 'done) "✓"]
      [(eq? st 'blocked) "✗"]
      [(and (pair? st) (eq? (car st) 'in-progress))
       (if (cdr st) (format "▶ @~a" (cdr st)) "▶")]
      [(and (pair? st) (eq? (car st) 'ready))
       (if (cdr st) (format "● @~a" (cdr st)) "●")]
      [else "○"]))

  ;; Print tree recursively
  (define printed (make-hash))
  (define (print-tree task prefix is-last depth)
    (define branch (if is-last "└── " "├── "))
    (define status (format-status task))
    (cond
      [(hash-ref printed task #f)
       ;; Already printed - show reference
       (printf "~a~a~a ~a (→ see above)~n" prefix branch status task)]
      [(>= depth 10)
       (printf "~a~a... (max depth)~n" prefix branch)]
      [else
       (hash-set! printed task #t)
       (printf "~a~a~a ~a~n" prefix branch status task)
       ;; Get children (tasks that depend on this one)
       (define children (hash-ref dependents task '()))
       (define child-prefix (string-append prefix (if is-last "    " "│   ")))
       (for ([child children]
             [i (in-naturals)])
         (print-tree child child-prefix (= i (sub1 (length children))) (add1 depth)))]))

  ;; Print legend
  (displayln "Legend: ✓ done  ● ready  ▶ in-progress  ✗ blocked  ○ backlog")
  (newline)

  ;; Extract plan name from file path
  (define plan-name
    (let ([base (path->string (file-name-from-path (string->path file)))])
      (regexp-replace #rx"\\.(dfl|spl)$" base "")))

  ;; Print unified tree with virtual root
  (printf "~a~n" plan-name)
  (for ([task root-tasks]
        [i (in-naturals)])
    (define is-last-root (= i (sub1 (length root-tasks))))
    (define branch (if is-last-root "└── " "├── "))
    (define status (format-status task))
    (printf "~a~a ~a~n" branch status task)
    (hash-set! printed task #t)
    ;; Get children (tasks that depend on this one)
    (define children (hash-ref dependents task '()))
    (define child-prefix (if is-last-root "    " "│   "))
    (for ([child children]
          [j (in-naturals)])
      (print-tree child child-prefix (= j (sub1 (length children))) 1)))

  ;; Summary
  (newline)
  (printf "Tasks: ~a backlog, ~a ready, ~a in-progress, ~a blocked, ~a done~n"
          (length backlog) (length ready) (length in-progress) (length blocked) (length done)))

;; DAG rendering inspired by ascii-dag by Ashutosh Mahala
;; https://github.com/AshutoshMahala/ascii-dag
;; Implements Sugiyama layered layout with median crossing reduction
(define (cmd-board-dag file)
  "Show DAG with Sugiyama-style layered layout and edge routing (ascii-dag style)"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))
  (display-plan-header file)

  ;; Build status lookup
  (define status-map (make-hash))
  (for ([task done]) (hash-set! status-map task 'done))
  (for ([task blocked]) (hash-set! status-map task 'blocked))
  (for ([pair in-progress])
    (hash-set! status-map (car pair) (cons 'in-progress (cdr pair))))
  (for ([pair ready])
    (hash-set! status-map (car pair) (cons 'ready (cdr pair))))
  (for ([task backlog]) (hash-set! status-map task 'backlog))

  ;; Get dependencies: task -> list of tasks it depends on (parents)
  (define deps (extract-task-dependencies theory))
  (define all-tasks (extract-all-tasks conclusions))

  ;; Build children map: task -> list of tasks that depend on it
  (define children-map (make-hash))
  (for ([task all-tasks])
    (for ([parent (hash-ref deps task '())])
      (hash-update! children-map parent (λ (lst) (cons task lst)) '())))

  ;; Compute layers via longest-path algorithm (tasks with no deps = layer 0)
  (define task-layer (make-hash))
  (define (compute-layer task)
    (cond
      [(hash-has-key? task-layer task) (hash-ref task-layer task)]
      [else
       (define task-deps (hash-ref deps task '()))
       (define layer
         (if (null? task-deps)
             0
             (add1 (apply max (map compute-layer task-deps)))))
       (hash-set! task-layer task layer)
       layer]))
  (for ([task all-tasks]) (compute-layer task))

  ;; Group tasks by layer
  (define layers (make-hash))
  (for ([(task layer) task-layer])
    (hash-update! layers layer (λ (lst) (cons task lst)) '()))
  (define max-layer (if (hash-empty? layers) 0 (apply max (hash-keys layers))))

  ;; Initial sort by name for determinism
  (for ([layer (in-range (add1 max-layer))])
    (hash-set! layers layer (sort (hash-ref layers layer '()) string<?)))

  ;; Median-based crossing reduction (ascii-dag style)
  ;; Top-down: order nodes by median position of their parents
  ;; Bottom-up: order nodes by median position of their children
  (define (median lst)
    (if (null? lst) 0
        (let ([sorted (sort lst <)])
          (if (odd? (length sorted))
              (list-ref sorted (quotient (length sorted) 2))
              (/ (+ (list-ref sorted (sub1 (quotient (length sorted) 2)))
                    (list-ref sorted (quotient (length sorted) 2)))
                 2)))))

  ;; Get position of task in its layer
  (define (get-task-slot task layer-tasks)
    (for/first ([t layer-tasks] [i (in-naturals)] #:when (equal? t task)) i))

  ;; Crossing reduction passes (2 iterations like ascii-dag)
  (for ([_ (in-range 2)])
    ;; Top-down pass: order by median of parent positions
    (for ([level (in-range 1 (add1 max-layer))])
      (define parent-level-tasks (hash-ref layers (sub1 level) '()))
      (define level-tasks (hash-ref layers level '()))
      (define task-medians
        (for/list ([task level-tasks])
          (define parents (hash-ref deps task '()))
          (define parent-positions
            (filter-map (λ (p) (get-task-slot p parent-level-tasks)) parents))
          (cons task (if (null? parent-positions)
                         (get-task-slot task level-tasks)
                         (median parent-positions)))))
      (hash-set! layers level
                 (map car (sort task-medians < #:key cdr))))

    ;; Bottom-up pass: order by median of child positions
    (for ([level (in-range (sub1 max-layer) -1 -1)])
      (define child-level-tasks (hash-ref layers (add1 level) '()))
      (define level-tasks (hash-ref layers level '()))
      (define task-medians
        (for/list ([task level-tasks])
          (define children (hash-ref children-map task '()))
          (define child-positions
            (filter-map (λ (c) (get-task-slot c child-level-tasks)) children))
          (cons task (if (null? child-positions)
                         (get-task-slot task level-tasks)
                         (median child-positions)))))
      (hash-set! layers level
                 (map car (sort task-medians < #:key cdr)))))

  ;; Format status indicator
  (define (format-status task)
    (define st (hash-ref status-map task 'backlog))
    (cond
      [(eq? st 'done) "✓"]
      [(eq? st 'blocked) "✗"]
      [(and (pair? st) (eq? (car st) 'in-progress)) "▶"]
      [(and (pair? st) (eq? (car st) 'ready)) "●"]
      [else "○"]))

  ;; Format node as boxed: [✓ task]
  (define (format-node task)
    (format "[~a ~a]" (format-status task) task))

  ;; Calculate max node width for spacing
  (define max-node-width
    (apply max 8 (map (λ (t) (string-length (format-node t))) all-tasks)))
  (define node-spacing 3)
  (define slot-width (+ max-node-width node-spacing))

  ;; Assign positions within each layer
  (define task-pos (make-hash))
  (define max-layer-width 0)
  (for ([layer (in-range (add1 max-layer))])
    (define layer-tasks (hash-ref layers layer '()))
    (set! max-layer-width (max max-layer-width (length layer-tasks)))
    (for ([task layer-tasks]
          [slot (in-naturals)])
      (hash-set! task-pos task (cons layer slot))))

  ;; Calculate total width
  (define total-width (* max-layer-width slot-width))

  ;; Helper: get horizontal center position for a task (left-aligned)
  (define (task-center task)
    (define pos (hash-ref task-pos task))
    (define slot (cdr pos))
    (+ (* slot slot-width) (quotient slot-width 2)))

  ;; Helper: create a mutable character vector for a line
  (define (make-line-vec width)
    (make-vector width #\space))

  (define (vec-set! vec pos char)
    (when (and (>= pos 0) (< pos (vector-length vec)))
      (vector-set! vec pos char)))

  (define (vec-ref vec pos)
    (if (and (>= pos 0) (< pos (vector-length vec)))
        (vector-ref vec pos)
        #\space))

  (define (vec->string vec)
    (list->string (vector->list vec)))

  ;; Helper: trim only trailing whitespace
  (define (rtrim str)
    (regexp-replace #rx"[ ]+$" str ""))

  ;; Print legend
  (displayln "Legend: ✓ done  ● ready  ▶ in-progress  ✗ blocked  ○ backlog")
  (newline)

  ;; Get edges landing in the next layer (from this layer or earlier layers)
  (define (get-edges-to-next-layer layer)
    (define next-layer-tasks (hash-ref layers (add1 layer) '()))
    ;; Edges from THIS layer to next layer
    (define direct-edges
      (for*/list ([parent (hash-ref layers layer '())]
                  [child (hash-ref children-map parent '())]
                  #:when (= (hash-ref task-layer child -1) (add1 layer)))
        (list (task-center parent) (task-center child) parent child 'direct)))
    ;; Edges from EARLIER layers to next layer (skip-level edges landing here)
    (define skip-edges
      (for*/list ([earlier-layer (in-range 0 layer)]
                  [parent (hash-ref layers earlier-layer '())]
                  [child (hash-ref children-map parent '())]
                  #:when (= (hash-ref task-layer child -1) (add1 layer)))
        (list (task-center parent) (task-center child) parent child 'skip)))
    (append direct-edges skip-edges))

  ;; Get pass-through positions (edges that skip this gap entirely)
  (define (get-pass-through-positions layer)
    (for*/list ([earlier-layer (in-range 0 (add1 layer))]
                [parent (hash-ref layers earlier-layer '())]
                [child (hash-ref children-map parent '())]
                #:when (> (hash-ref task-layer child -1) (add1 layer)))
      (task-center parent)))

  ;; Draw connections between layers (ascii-dag style with skip-level support)
  (define (draw-layer-connections layer)
    (define edges (get-edges-to-next-layer layer))
    (define pass-through (remove-duplicates (get-pass-through-positions layer)))

    (when (or (not (null? edges)) (not (null? pass-through)))
      ;; Separate direct edges (from this layer) and skip edges (from earlier)
      (define direct-edges (filter (λ (e) (eq? (fifth e) 'direct)) edges))
      (define skip-edges (filter (λ (e) (eq? (fifth e) 'skip)) edges))

      (define direct-from (remove-duplicates (map first direct-edges)))
      (define skip-from (remove-duplicates (map first skip-edges)))
      (define all-from (remove-duplicates (append direct-from skip-from)))
      (define all-to (remove-duplicates (map second edges)))
      (define all-positions (remove-duplicates (append all-from all-to pass-through)))

      ;; Check if all direct edges are straight vertical (from = to)
      (define all-edges-straight
        (and (null? skip-edges)
             (andmap (λ (e) (= (first e) (second e))) direct-edges)))

      (cond
        [(null? all-positions)
         (void)]  ; nothing to draw

        [(and all-edges-straight (null? pass-through))
         ;; Simple case: all straight, no pass-throughs
         (define line1 (make-line-vec total-width))
         (define line2 (make-line-vec total-width))
         (for ([from direct-from])
           (vec-set! line1 from #\│)
           (vec-set! line2 from #\↓))
         (displayln (rtrim (vec->string line1)))
         (displayln (rtrim (vec->string line2)))]

        [all-edges-straight
         ;; Straight edges with pass-throughs: two lines only
         (define line1 (make-line-vec total-width))
         (define line2 (make-line-vec total-width))
         ;; Pass-throughs first (so arrows can overwrite)
         (for ([pos pass-through])
           (vec-set! line1 pos #\│)
           (vec-set! line2 pos #\│))
         ;; Then direct edges (arrows take precedence)
         (for ([from direct-from])
           (vec-set! line1 from #\│)
           (vec-set! line2 from #\↓))
         (displayln (rtrim (vec->string line1)))
         (displayln (rtrim (vec->string line2)))]

        [else
         ;; Complex case: need horizontal routing
         ;; Only include sources and targets in the bar span (not pass-through-only positions)
         (define bar-positions (remove-duplicates (append all-from all-to)))
         (define min-pos (if (null? bar-positions) 0 (apply min bar-positions)))
         (define max-pos (if (null? bar-positions) 0 (apply max bar-positions)))

         ;; Line 1: Vertical drops from sources + pass-through
         (define line1 (make-line-vec total-width))
         (for ([from direct-from])
           (vec-set! line1 from #\│))
         (for ([pos pass-through])
           (vec-set! line1 pos #\│))
         (for ([from skip-from])
           (vec-set! line1 from #\│))
         (displayln (rtrim (vec->string line1)))

         ;; Line 2: Horizontal routing bar with proper corners
         (define line2 (make-line-vec total-width))

         ;; Draw horizontal line across the bar span (only between sources and targets)
         (when (and (not (null? bar-positions)) (not (= min-pos max-pos)))
           (for ([pos (in-range min-pos (add1 max-pos))])
             (vec-set! line2 pos #\─)))

         ;; Place proper junction characters
         (for ([pos all-positions])
           (define is-direct-source (member pos direct-from))
           (define is-skip-source (member pos skip-from))
           (define is-source (or is-direct-source is-skip-source))
           (define is-target (member pos all-to))
           (define is-pass-through (member pos pass-through))
           (define in-bar-span (and (>= pos min-pos) (<= pos max-pos)))
           (define is-left-edge (= pos min-pos))
           (define is-right-edge (= pos max-pos))

           (define char
             (cond
               ;; Pass-through only (continues down without connecting here)
               [(and is-pass-through (not is-source) (not is-target))
                (cond
                  [(not in-bar-span) #\│]  ; outside bar, just vertical
                  [(and is-left-edge is-right-edge) #\│]
                  [else #\┼])]  ; crosses the bar
               ;; Both source and target at same position
               [(and is-source is-target)
                (cond
                  [(and is-left-edge is-right-edge) #\│]
                  [is-left-edge #\├]
                  [is-right-edge #\┤]
                  [else #\┼])]
               ;; Target with pass-through at same position (up, horizontal, down continues)
               [(and is-target is-pass-through)
                (cond
                  [(and is-left-edge is-right-edge) #\│]
                  [is-left-edge #\├]   ; up + right + down
                  [is-right-edge #\┤]  ; up + left + down
                  [else #\┼])]
               ;; Source only (line comes from above)
               [is-source
                (cond
                  [(and is-left-edge is-right-edge) #\│]
                  [is-left-edge #\└]
                  [is-right-edge #\┘]
                  [else #\┴])]
               ;; Target only (line goes down)
               [is-target
                (cond
                  [(and is-left-edge is-right-edge) #\│]
                  [is-left-edge #\┌]
                  [is-right-edge #\┐]
                  [else #\┬])]
               [else #\─]))
           (vec-set! line2 pos char))

         (displayln (rtrim (vec->string line2)))

         ;; Line 3: Arrows pointing to targets + pass-through continues
         (define line3 (make-line-vec total-width))
         (for ([to all-to])
           (vec-set! line3 to #\↓))
         (for ([pos pass-through])
           (when (not (member pos all-to))
             (vec-set! line3 pos #\│)))
         (displayln (rtrim (vec->string line3)))])))

  ;; Draw each layer and its connections
  (for ([layer (in-range (add1 max-layer))])
    (define layer-tasks (hash-ref layers layer '()))

    ;; Draw the node row (left-aligned)
    (define node-line (make-line-vec total-width))
    (for ([task layer-tasks]
          [slot (in-naturals)])
      (define node-str (format-node task))
      (define center (+ (* slot slot-width) (quotient slot-width 2)))
      (define start (- center (quotient (string-length node-str) 2)))
      (for ([c node-str]
            [i (in-naturals)])
        (vec-set! node-line (+ start i) c)))
    (displayln (rtrim (vec->string node-line)))

    ;; Draw edges to next layer (if not the last layer)
    (when (< layer max-layer)
      (draw-layer-connections layer)))

  ;; Summary
  (newline)
  (printf "Tasks: ~a backlog, ~a ready, ~a in-progress, ~a blocked, ~a done~n"
          (length backlog) (length ready) (length in-progress) (length blocked) (length done)))

(define (display-board-details theory conclusions backlog ready in-progress blocked done)
  "Display verbose details below the board"
  (define block-reasons (extract-block-reasons theory))
  (define task-deps (extract-task-dependencies theory))
  (define assign-details (extract-assignment-details theory))
  (define completed-tasks (remove-duplicates (extract-completed-tasks conclusions)))

  ;; Blocked tasks with reasons
  (unless (null? blocked)
    (newline)
    (displayln "BLOCKED:")
    (for ([task blocked])
      (define reason (hash-ref block-reasons task #f))
      (if reason
          (printf "  ~a - ~a~n" task reason)
          (printf "  ~a~n" task))))

  ;; Backlog tasks with dependencies
  (unless (null? backlog)
    (newline)
    (displayln "BACKLOG (waiting on):")
    (for ([task backlog])
      (define deps (hash-ref task-deps task #f))
      (if deps
          (let ([pending (filter (λ (d) (not (member d completed-tasks))) deps)])
            (if (null? pending)
                (printf "  ~a - ready (no pending deps)~n" task)
                (printf "  ~a - needs: ~a~n" task (string-join pending ", "))))
          (printf "  ~a - (no dependency info)~n" task))))

  ;; Ready/In-progress with assignment justifications
  (define active-tasks (append ready in-progress))
  (unless (null? active-tasks)
    (newline)
    (displayln "ASSIGNMENTS:")
    (for ([task-pair active-tasks])
      (when (pair? task-pair)
        (define task (car task-pair))
        (define agent (cdr task-pair))
        (when agent
          (define key (format "~a_~a" task agent))
          (define info (hash-ref assign-details key #f))
          (define just (and info (hash-ref info 'justification #f)))
          (if just
              (printf "  ~a → ~a - ~a~n" task agent just)
              (printf "  ~a → ~a~n" task agent)))))))

(define (cmd-board-verbose file)
  "Show kanban board view with verbose details"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))
  (display-plan-header file)

  (define col-width 14)

  ;; Header
  (displayln "┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐")
  (printf "│~a│~a│~a│~a│~a│~n"
          (pad-string "  BACKLOG" col-width)
          (pad-string "   READY" col-width)
          (pad-string " IN PROGRESS" col-width)
          (pad-string "  BLOCKED" col-width)
          (pad-string "    DONE" col-width))
  (displayln "├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤")

  ;; Find max rows
  (define max-rows (max 1 (length backlog) (length ready) (length in-progress) (length blocked) (length done)))

  ;; Print rows
  (for ([i (in-range max-rows)])
    (define b-task (if (< i (length backlog)) (list-ref backlog i) ""))
    (define r-task (if (< i (length ready)) (list-ref ready i) ""))
    (define p-task (if (< i (length in-progress)) (list-ref in-progress i) ""))
    (define k-task (if (< i (length blocked)) (list-ref blocked i) ""))
    (define d-task (if (< i (length done)) (list-ref done i) ""))
    (printf "│~a│~a│~a│~a│~a│~n"
            (format-task-cell b-task col-width)
            (format-task-cell r-task col-width)
            (format-task-cell p-task col-width)
            (format-task-cell k-task col-width)
            (format-task-cell d-task col-width)))

  (displayln "└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘")

  ;; Summary
  (newline)
  (printf "Tasks: ~a backlog, ~a ready, ~a in-progress, ~a blocked, ~a done~n"
          (length backlog) (length ready) (length in-progress) (length blocked) (length done))

  ;; Verbose details
  (display-board-details theory conclusions backlog ready in-progress blocked done))

(define (cmd-board-json file)
  "Show kanban board as JSON"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))

  ;; Convert pairs to hashes for JSON
  (define ready-json
    (map (λ (r)
           (if (pair? r)
               (if (cdr r)
                   (hasheq 'task (car r) 'assignee (cdr r))
                   (hasheq 'task (car r)))
               (hasheq 'task r)))
         ready))

  (define in-progress-json
    (map (λ (p)
           (if (pair? p)
               (if (cdr p)
                   (hasheq 'task (car p) 'agent (cdr p))
                   (hasheq 'task (car p)))
               (hasheq 'task p)))
         in-progress))

  (define meta-cache (build-ast-meta-cache file))
  (define plan-meta (hash-ref meta-cache "plan" #f))

  (displayln (jsexpr->string
              (hasheq 'backlog backlog
                      'ready ready-json
                      'in_progress in-progress-json
                      'blocked blocked
                      'done done
                      'plan (or plan-meta 'null)))))

(define (cmd-board-agent file agent)
  "Show kanban board filtered by agent"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))
  (display-plan-header file)

  ;; Filter to show only tasks relevant to this agent
  (define agent-ready (filter (λ (r) (and (pair? r) (equal? (cdr r) agent))) ready))
  (define agent-in-progress (filter (λ (p) (and (pair? p) (equal? (cdr p) agent))) in-progress))

  (define col-width 14)

  (printf "Board for agent: ~a~n" agent)
  (displayln "┌──────────────┬──────────────┬──────────────┐")
  (printf "│~a│~a│~a│~n"
          (pad-string "   READY" col-width)
          (pad-string " IN PROGRESS" col-width)
          (pad-string "    DONE" col-width))
  (displayln "├──────────────┼──────────────┼──────────────┤")

  (define max-rows (max 1 (length agent-ready) (length agent-in-progress) (length done)))

  (for ([i (in-range max-rows)])
    (define r-task (if (< i (length agent-ready)) (list-ref agent-ready i) ""))
    (define p-task (if (< i (length agent-in-progress)) (list-ref agent-in-progress i) ""))
    (define d-task (if (< i (length done)) (list-ref done i) ""))
    (printf "│~a│~a│~a│~n"
            (format-task-cell r-task col-width)
            (format-task-cell p-task col-width)
            (format-task-cell d-task col-width)))

  (displayln "└──────────────┴──────────────┴──────────────┘")
  (newline)
  (printf "Your tasks: ~a ready, ~a in-progress~n"
          (length agent-ready) (length agent-in-progress)))

(define (cmd-board-agent-json file agent)
  "Show kanban board as JSON filtered by agent"
  (define-values (theory conclusions _fmt) (load-and-reason file))
  (define-values (backlog ready in-progress blocked done) (categorize-tasks conclusions theory))

  ;; Filter to this agent's tasks
  (define agent-ready (filter (λ (r) (and (pair? r) (equal? (cdr r) agent))) ready))
  (define agent-in-progress (filter (λ (p) (and (pair? p) (equal? (cdr p) agent))) in-progress))

  (define ready-json (map (λ (r) (hasheq 'task (car r))) agent-ready))
  (define in-progress-json (map (λ (p) (hasheq 'task (car p))) agent-in-progress))

  (displayln (jsexpr->string
              (hasheq 'agent agent
                      'ready ready-json
                      'in_progress in-progress-json
                      'done done))))

;; ============================================================================
;; Process Mining Integration (REQ-001)
;; ============================================================================

;; Default naming convention patterns for predicate abstraction
;; Maps action prefixes to activity names
(define default-action-prefixes
  '("task" "ready" "claimed" "blocked" "unblocked" "done" "completed"
    "depends" "assigned" "discovered" "verified" "failed" "observed"))

;; Extract activity and bindings from a predicate name using naming conventions
;; E.g., "done_auth" -> (values "done" #hash(("task" . "auth")))
;;       "assignTo_auth_security" -> (values "assignTo" #hash(("task" . "auth") ("agent" . "security")))
(define (abstract-predicate name)
  (define parts (string-split name "_"))
  (cond
    ;; Single part - activity only
    [(= (length parts) 1)
     (values name (hash))]
    ;; Two parts: action_subject
    [(= (length parts) 2)
     (values (first parts)
             (hash "task" (second parts)))]
    ;; Three or more parts: action_subject_agent or action_subject1_subject2...
    [else
     (define action (first parts))
     (define rest-parts (rest parts))
     (cond
       ;; assignTo pattern: assignTo_task_agent
       [(string=? action "assignTo")
        (values action
                (hash "task" (string-join (drop-right rest-parts 1) "_")
                      "agent" (last rest-parts)))]
       ;; depends pattern: depends_task_on_other
       [(string=? action "depends")
        (if (and (>= (length rest-parts) 3)
                 (equal? (second rest-parts) "on"))
            (values action
                    (hash "task" (first rest-parts)
                          "dependency" (string-join (cddr rest-parts) "_")))
            (values action
                    (hash "task" (string-join rest-parts "_"))))]
       ;; Default: action_subject (join remaining parts as subject)
       [else
        (values action
                (hash "task" (string-join rest-parts "_")))])]))

;; Format seconds since epoch as ISO timestamp
(define (seconds->iso-timestamp secs)
  (define d (seconds->date secs))
  (format "~a-~a-~aT~a:~a:~aZ"
          (date-year d)
          (~a (date-month d) #:min-width 2 #:pad-string "0")
          (~a (date-day d) #:min-width 2 #:pad-string "0")
          (~a (date-hour d) #:min-width 2 #:pad-string "0")
          (~a (date-minute d) #:min-width 2 #:pad-string "0")
          (~a (date-second d) #:min-width 2 #:pad-string "0")))

;; Convert DFL file to event log using spindle's AST
;; Each fact becomes an event, with annotations providing timestamp/agent
(define (dfl-file-to-event-log file-path #:debug [debug? #f])
  (define case-id (path->string (file-name-from-path file-path)))

  ;; Parse the theory to get all facts with their annotations
  (define theory (parse-dfl-file file-path))
  (define facts
    (filter (λ (r) (eq? (rule-rule-type r) RULE-TYPE-FACT))
            (theory-all-rules theory)))

  ;; Find earliest explicit timestamp to use as fallback for initial facts
  ;; This ensures plan creation facts sort before later discoveries
  (define explicit-timestamps
    (filter values
            (for/list ([r facts])
              (annotations-ref (get-rule-annotations r) "timestamp" #f))))

  (define fallback-timestamp
    (if (null? explicit-timestamps)
        ;; No timestamps - use file modification time
        (seconds->iso-timestamp (file-or-directory-modify-seconds file-path))
        ;; Use earliest timestamp (plan creation time)
        (first (sort explicit-timestamps string<?))))

  (when debug?
    (printf "DEBUG: theory parser found ~a facts from ~a\n"
            (length facts) file-path)
    (printf "DEBUG: fallback timestamp: ~a\n" fallback-timestamp))

  ;; Build events from facts, extracting annotations
  (define events
    (for/list ([r facts])
      (define head (rule-head r))
      (define lit (if (list? head) (first head) head))
      (define literal-str (literal->string lit))
      (define-values (activity bindings) (abstract-predicate literal-str))

      ;; Get annotations from the rule
      (define annots (get-rule-annotations r))
      (define timestamp (annotations-ref annots "timestamp" #f))
      (define agent (annotations-ref annots "agent" #f))

      (when debug?
        (printf "DEBUG:   ~a: ~a @ ~a (agent: ~a)\n"
                (rule-label r) literal-str timestamp agent))

      ;; Convert annotations hash to regular hash for event
      (define event-annots
        (if (annotations-empty? annots)
            (hash)
            (for/hash ([(k v) (in-hash (annotations-entries annots))])
              (values k v))))

      ;; Use explicit timestamp if available, otherwise fallback
      (make-event (or timestamp fallback-timestamp)
                  activity
                  bindings
                  #:actor agent
                  #:annotations event-annots)))

  ;; Sort events by timestamp and create case
  (define sorted-events
    (sort events string<? #:key event-timestamp))

  (make-event-log (list (make-case case-id sorted-events))
                  #:metadata (hash "source" file-path
                                   "extracted" (format-iso-timestamp))))

;; Convert multiple DFL files to a single event log
;; Each file becomes a separate case
(define (dfl-files-to-event-log file-paths #:debug [debug? #f])
  (define cases
    (for/list ([path file-paths])
      (define log (dfl-file-to-event-log path #:debug debug?))
      (first (event-log-cases log))))

  ;; Convert paths to strings safely
  (define (path-or-string->string p)
    (if (path? p) (path->string p) p))

  (make-event-log cases
                  #:metadata (hash "sources" (map path-or-string->string file-paths)
                                   "extracted" (format-iso-timestamp)
                                   "trace-count" (length cases))))

;; ============================================================================
;; Extract-log command
;; ============================================================================

(define (cmd-extract-log files #:format [fmt "json"])
  "Extract event log from DFL files"
  (define log (dfl-files-to-event-log files))

  ;; Helper to convert hash with string keys to hasheq with symbol keys for JSON
  (define (hash->jsexpr h)
    (if (hash? h)
        (for/hasheq ([(k v) (in-hash h)])
          (values (if (symbol? k) k (string->symbol k))
                  (if (hash? v) (hash->jsexpr v) v)))
        h))

  (case fmt
    [("json")
     ;; Output as JSON matching spindle/mining's json->event-log format
     (define cases-json
       (for/list ([c (event-log-cases log)])
         (hasheq 'id (case-id c)
                 'events
                 (for/list ([e (case-events c)])
                   (hasheq 'timestamp (event-timestamp e)
                           'activity (event-activity e)
                           'bindings (hash->jsexpr (event-bindings e))
                           'actor (or (event-actor e) 'null)
                           'annotations (hash->jsexpr (event-annotations e)))))))
     (displayln (jsexpr->string
                 (hasheq 'cases cases-json
                         'metadata (hash->jsexpr (event-log-metadata log)))))]
    [("summary")
     ;; Output summary
     (printf "Event Log Summary~n")
     (printf "=================~n")
     (printf "Cases: ~a~n" (length (event-log-cases log)))
     (define total-events
       (for/sum ([c (event-log-cases log)])
         (length (case-events c))))
     (printf "Total events: ~a~n" total-events)
     (newline)
     (for ([c (event-log-cases log)])
       (printf "Case: ~a (~a events)~n" (case-id c) (length (case-events c)))
       (for ([e (case-events c)])
         (printf "  ~a: ~a ~a~n"
                 (event-timestamp e)
                 (event-activity e)
                 (event-bindings e))))]
    [else
     (printf "Unknown format: ~a. Use 'json' or 'summary'.~n" fmt)]))

;; ============================================================================
;; Learn command
;; ============================================================================

(define (cmd-learn files
                   #:format [fmt "dfl"]
                   #:min-support [min-support 1]
                   #:min-confidence [min-confidence 0.5]
                   #:debug [debug? #f])
  "Mine rules from DFL plan traces"
  (define log (dfl-files-to-event-log files))

  ;; Run mining
  (define result (mine-rules log
                             #:min-support min-support
                             #:min-confidence min-confidence
                             #:debug debug?))

  (case fmt
    [("dfl")
     ;; Output as DFL
     (display (mining-result->dfl result))]
    [("json")
     ;; Output as JSON
     (displayln (mining-result->json result))]
    [("summary")
     ;; Output summary
     (printf "Mining Results~n")
     (printf "==============~n")
     (printf "Traces: ~a~n" (length (event-log-cases log)))
     (printf "Rules learned: ~a~n" (length (mining-result-rules result)))
     (printf "Conflicts detected: ~a~n" (length (mining-result-conflicts result)))
     (printf "Choice points: ~a~n" (length (mining-result-choice-points result)))
     (newline)

     (unless (null? (mining-result-rules result))
       (displayln "Learned Rules:")
       (for ([lr (mining-result-rules result)])
         (printf "  ~a (support: ~a, confidence: ~a)~n"
                 (rule->string (learned-rule-rule lr))
                 (learned-rule-support lr)
                 (real->decimal-string (learned-rule-confidence lr) 2))))

     (unless (null? (mining-result-conflicts result))
       (newline)
       (displayln "Conflicts:")
       (for ([c (mining-result-conflicts result)])
         (printf "  ~a: ~a~n"
                 (conflict-type c)
                 (conflict-activities c))))

     (unless (null? (mining-result-choice-points result))
       (newline)
       (displayln "Choice Points:")
       (for ([cp (mining-result-choice-points result)])
         (printf "  After ~a: ~a~n"
                 (choice-point-predecessor cp)
                 (choice-point-alternatives cp))))]
    [else
     (printf "Unknown format: ~a. Use 'dfl', 'json', or 'summary'.~n" fmt)]))

;; ============================================================================
;; Validate-rules command (REQ-001.6)
;; ============================================================================

;; Compare a learned rule against existing rules to find conflicts
;; Returns a list of conflict descriptions
(define (find-rule-conflicts learned-rule existing-rules)
  (define lr-rule (learned-rule-rule learned-rule))
  (define lr-head (rule-head lr-rule))
  (define lr-body (rule-body lr-rule))

  (for/list ([er existing-rules]
             #:when (let ()
                      (define er-head (rule-head er))
                      ;; Check if heads conflict (same literal, opposite polarity)
                      (for/or ([lh lr-head])
                        (for/or ([eh er-head])
                          (and (equal? (literal-name lh) (literal-name eh))
                               (not (equal? (literal-negation? lh)
                                            (literal-negation? eh))))))))
    (hash 'learned-rule (rule->string lr-rule)
          'existing-rule (rule->string er)
          'existing-label (rule-label er)
          'type 'head-conflict)))

;; Check if a learned rule is already covered by existing rules
(define (rule-covered? learned-rule existing-rules)
  (define lr-rule (learned-rule-rule learned-rule))
  (define lr-head (rule-head lr-rule))
  (define lr-body (rule-body lr-rule))

  (for/or ([er existing-rules])
    (define er-head (rule-head er))
    (define er-body (rule-body er))
    ;; Check if existing rule has same head and body
    (and (equal? (length lr-head) (length er-head))
         (equal? (length lr-body) (length er-body))
         (for/and ([lh lr-head])
           (for/or ([eh er-head])
             (and (equal? (literal-name lh) (literal-name eh))
                  (equal? (literal-negation? lh) (literal-negation? eh)))))
         (for/and ([lb lr-body])
           (for/or ([eb er-body])
             (and (equal? (literal-name lb) (literal-name eb))
                  (equal? (literal-negation? lb) (literal-negation? eb))))))))

(define (cmd-validate-rules trace-files existing-file
                            #:format [fmt "summary"]
                            #:min-confidence [min-conf 0.7])
  "Validate learned rules against existing DFL rules"
  ;; Mine rules from traces
  (define log (dfl-files-to-event-log trace-files))
  (define result (mine-rules log #:min-support 1 #:min-confidence 0.0))
  (define learned-rules (mining-result-rules result))

  ;; Parse existing rules
  (define existing-theory (parse-dfl-file existing-file))
  (define existing-rules
    (filter (λ (r) (not (eq? (rule-rule-type r) RULE-TYPE-FACT)))
            (theory-all-rules existing-theory)))

  ;; Categorize learned rules
  (define high-confidence-rules
    (filter (λ (lr) (>= (learned-rule-confidence lr) min-conf)) learned-rules))
  (define low-confidence-rules
    (filter (λ (lr) (< (learned-rule-confidence lr) min-conf)) learned-rules))

  ;; Find conflicts and coverage
  (define conflicts
    (append-map (λ (lr) (find-rule-conflicts lr existing-rules)) learned-rules))
  (define covered-rules
    (filter (λ (lr) (rule-covered? lr existing-rules)) learned-rules))
  (define new-rules
    (filter (λ (lr) (not (rule-covered? lr existing-rules))) learned-rules))

  (case fmt
    [("summary")
     (displayln "Validation Report")
     (displayln "=================")
     (printf "Traces analyzed: ~a~n" (length (event-log-cases log)))
     (printf "Rules learned: ~a~n" (length learned-rules))
     (printf "Existing rules: ~a~n" (length existing-rules))
     (newline)

     (displayln "Coverage:")
     (printf "  Already covered: ~a rules~n" (length covered-rules))
     (printf "  New patterns: ~a rules~n" (length new-rules))
     (newline)

     (displayln "Confidence:")
     (printf "  High confidence (≥~a): ~a rules~n"
             (real->decimal-string min-conf 2)
             (length high-confidence-rules))
     (printf "  Low confidence (<~a): ~a rules (review recommended)~n"
             (real->decimal-string min-conf 2)
             (length low-confidence-rules))
     (newline)

     (if (null? conflicts)
         (displayln "Conflicts: None detected")
         (begin
           (printf "Conflicts: ~a detected~n" (length conflicts))
           (for ([c conflicts])
             (printf "  ! ~a conflicts with ~a~n"
                     (hash-ref c 'learned-rule)
                     (hash-ref c 'existing-label)))))
     (newline)

     (unless (null? new-rules)
       (displayln "New Rules (not in existing DFL):")
       (for ([lr new-rules])
         (printf "  ~a~n    support: ~a, confidence: ~a~n"
                 (rule->string (learned-rule-rule lr))
                 (learned-rule-support lr)
                 (real->decimal-string (learned-rule-confidence lr) 2))))

     (unless (null? low-confidence-rules)
       (newline)
       (displayln "Low Confidence Rules (review recommended):")
       (for ([lr low-confidence-rules])
         (printf "  ~a~n    support: ~a, confidence: ~a~n"
                 (rule->string (learned-rule-rule lr))
                 (learned-rule-support lr)
                 (real->decimal-string (learned-rule-confidence lr) 2))))]

    [("json")
     (displayln
      (jsexpr->string
       (hasheq 'traces (length (event-log-cases log))
               'learned_rules (length learned-rules)
               'existing_rules (length existing-rules)
               'coverage (hasheq 'covered (length covered-rules)
                                 'new (length new-rules))
               'confidence (hasheq 'high (length high-confidence-rules)
                                   'low (length low-confidence-rules)
                                   'threshold min-conf)
               'conflicts conflicts
               'new_rules (for/list ([lr new-rules])
                            (hasheq 'rule (rule->string (learned-rule-rule lr))
                                    'support (learned-rule-support lr)
                                    'confidence (learned-rule-confidence lr)))
               'low_confidence_rules (for/list ([lr low-confidence-rules])
                                       (hasheq 'rule (rule->string (learned-rule-rule lr))
                                               'support (learned-rule-support lr)
                                               'confidence (learned-rule-confidence lr))))))]
    [else
     (printf "Unknown format: ~a. Use 'summary' or 'json'.~n" fmt)]))

;; ============================================================================
;; Main
;; ============================================================================

(define (show-help)
  (displayln "hence - Multi-agent LLM plan coordination using defeasible logic")
  (newline)
  (displayln "Usage: hence <command> <file|url> [args...]")
  (newline)
  (displayln "Commands:")
  (displayln "  next <file> [--agent NAME]   Show next actions (optionally filter by agent)")
  (displayln "  status <file>                Show all conclusions")
  (displayln "  status <file> --trust [--policy POLICY] Show conclusions with trust weights")
  (displayln "  status <file> --at TIME      Show conclusions active at TIME (ISO8601 or 'now')")
  (displayln "  assign <file> [--agent NAME] Show agent assignments (optionally filter)")
  (displayln "  board <file> [--agent NAME] [-v] Show kanban board view")
  (displayln "  complete <file> <task> [--agent NAME] Mark task complete")
  (displayln "  claim <file> <task>          Mark task as in-progress (claimable)")
  (displayln "  unclaim <file> <task>        Release claimed task")
  (displayln "  block <file> <task> <reason> Mark task blocked")
  (displayln "  unblock <file> <task>        Remove block from task")
  (displayln "  assert <file> <dfl>          Assert discovery (fact/rule/defeater)")
  (displayln "  validate <file> [--strict] [--json]")
  (displayln "                               Check plan syntax (supports .dfl and .spl)")
  (newline)
  (displayln "Hence.run commands (remote plans):")
  (displayln "  new [file]                   Create hosted plan on hence.run")
  (displayln "  cp <src> [dst]               Copy between local/remote")
  (displayln "  ls                           List stored hosted plans")
  (displayln "  rm <url>                     Archive hosted plan")
  (newline)
  (displayln "Process mining commands:")
  (displayln "  extract-log <files...> [--format json|summary]")
  (displayln "                               Extract event log from DFL files")
  (displayln "  learn <files...> [--format dfl|json|summary] [--min-support N] [--min-confidence N]")
  (displayln "                               Mine rules from plan traces")
  (displayln "  validate-rules <traces...> --against <file> [--format summary|json]")
  (displayln "                               Compare learned vs existing rules")
  (newline)
  (displayln "Explanation commands:")
  (displayln "  explain <file> <literal> [--json]")
  (displayln "                               Why was this concluded?")
  (displayln "  why-not <file> <literal> [--json]")
  (displayln "                               Why was this NOT concluded?")
  (displayln "  describe <file> <labels...> [--json]")
  (displayln "                               Show rule/fact definitions and meta/annotations")
  (displayln "  require <file> <literal> [-v] [--assume FACTS] [--format json]")
  (displayln "                               What facts needed? (abduction with defeater analysis)")
  (displayln "  what-if <file> <facts...> [--json]")
  (displayln "                               What would be concluded if these facts were true?")
  (displayln "  trace <file>                 Full reasoning trace")
  (newline)
  (displayln "Interactive:")
  (displayln "  repl [file]                  Start interactive REPL (optionally load file)")
  (newline)
  (displayln "Reference:")
  (displayln "  llm                          Spindle Lisp format reference for LLMs (default)")
  (displayln "  llm spl                      Spindle Lisp format reference")
  (displayln "  llm dfl                      DFL format reference")
  (newline)
  (displayln "Identity:")
  (displayln "  whoami [--json]              Show Ed25519 public key")
  (displayln "  info <file> [--json]         Show plan metadata")
  (newline)
  (displayln "Environment:")
  (displayln "  HENCE_AGENT=<name>           Default agent for --agent flag")
  (newline)
  (displayln "Setup:")
  (displayln "  init <file.spl>              Create a new plan from template")
  (newline)
  (displayln "Integration:")
  (displayln "  skill init                   Install Claude Code skill to .claude/skills/hence/")
  (newline)
  (displayln "File formats:")
  (displayln "  .spl                         Spindle Lisp format (recommended for new plans)")
  (displayln "  .dfl                         Defeasible Logic format (legacy)")
  (newline)
  (displayln "Examples:")
  (displayln "  hence next project.dfl")
  (displayln "  hence status project.spl --trust")
  (displayln "  hence status project.spl --at 2026-01-21T10:00:00")
  (displayln "  hence explain project.dfl assignTo_auth_security --json")
  (displayln "  hence why-not project.dfl ready_tests")
  (displayln "  hence describe project.spl r-ready-auth --json")
  (displayln "  hence require project.dfl ready_tests -v --assume completed_auth")
  (displayln "  hence what-if project.dfl completed_models completed_auth")
  (displayln "  hence validate project.spl --strict --json")
  (displayln "  hence complete project.dfl models")
  (displayln "  hence extract-log plans/*.dfl --format json")
  (displayln "  hence learn plans/*.dfl --format dfl")
  (displayln "  hence repl project.spl")
  (newline)
  (displayln "Hence.run examples:")
  (displayln "  hence new plan.spl                          # Upload plan to hence.run")
  (displayln "  hence next https://hence.run/p/...          # Query remote plan")
  (displayln "  hence complete https://hence.run/p/... auth # Mark remote task done")
  (displayln "  hence cp https://hence.run/p/... local.spl  # Download remote plan")
  (displayln "  hence ls                                    # List stored plans"))

(define (show-command-help cmd)
  "Show usage help for a specific command"
  (case cmd
    [("next")      (displayln "Usage: hence next <file> [--agent NAME] [--json]")
                   (displayln "  Show next available actions from the plan.")
                   (displayln "  --agent NAME   Filter actions for a specific agent")
                   (displayln "  --json         Output as JSON")]
    [("status")    (displayln "Usage: hence status <file> [--trust] [--at TIME] [--json]")
                   (displayln "  Show all conclusions derived from the plan.")
                   (displayln "  --trust        Show trust weights")
                   (displayln "  --at TIME      Show conclusions at a specific time (ISO8601 or 'now')")
                   (displayln "  --json         Output as JSON")]
    [("board")     (displayln "Usage: hence board <file> [--agent NAME] [-v] [--tree] [--dag] [--json]")
                   (displayln "  Show kanban board view of tasks.")
                   (displayln "  --agent NAME   Filter board for a specific agent")
                   (displayln "  -v, --verbose  Show detailed backlog/blocked/assignment info")
                   (displayln "  -t, --tree     Show dependency tree view")
                   (displayln "  -d, --dag      Show DAG layout view")
                   (displayln "  --json         Output as JSON")]
    [("assign")    (displayln "Usage: hence assign <file> [--agent NAME] [--json]")
                   (displayln "  Show agent assignments (excludes completed, resolves superiority).")]
    [("complete")  (displayln "Usage: hence complete <file> <task> [--agent NAME]")
                   (displayln "  Mark a task as complete. Appends completed-TASK fact.")
                   (displayln "  --agent NAME   Agent performing completion (default: system)")]
    [("claim")     (displayln "Usage: hence claim <file> <task> [--agent NAME]")
                   (displayln "  Mark a task as in-progress. Appends claimed-TASK fact.")
                   (displayln "  --agent NAME   Agent claiming the task (default: system)")]
    [("unclaim")   (displayln "Usage: hence unclaim <file> <task> [--agent NAME]")
                   (displayln "  Release a claimed task.")]
    [("block")     (displayln "Usage: hence block <file> <task> <reason> --agent <name>")
                   (displayln "  Mark a task as blocked with a reason.")]
    [("unblock")   (displayln "Usage: hence unblock <file> <task> --agent <name>")
                   (displayln "  Remove block from a task.")]
    [("assert")    (displayln "Usage: hence assert <file> <spl> --agent <name> [--task TASK]")
                   (displayln "  Assert a discovery (fact, rule, or defeater).")
                   (displayln "\nExamples:")
                   (displayln "  hence assert plan.spl '(given discovered-issue)' --agent coder")
                   (displayln "  hence assert plan.spl '(normally r1 found-bug needs-fix)' --agent coder")]
    [("validate")  (displayln "Usage: hence validate <file> [--strict] [--json]")
                   (displayln "  Check plan syntax.")
                   (displayln "  --strict       Treat undefined literals as errors")
                   (displayln "  --json         Output as JSON")]
    [("explain")   (displayln "Usage: hence explain <file> <literal> [--json]")
                   (displayln "  Show why a literal was concluded.")]
    [("why-not")   (displayln "Usage: hence why-not <file> <literal> [--json]")
                   (displayln "  Show why a literal was NOT concluded.")]
    [("require")   (displayln "Usage: hence require <file> <literal> [-v] [--assume FACTS] [--format json]")
                   (displayln "  Show what facts are needed for a literal to be provable.")]
    [("what-if")   (displayln "Usage: hence what-if <file> <facts...> [--json]")
                   (displayln "  Show what would be concluded if hypothetical facts were true.")]
    [("describe")  (displayln "Usage: hence describe <file> <labels...> [--json]")
                   (displayln "  Show rule/fact definitions and metadata.")]
    [("trace")     (displayln "Usage: hence trace <file>")
                   (displayln "  Show full reasoning trace.")]
    [("repl")      (displayln "Usage: hence repl [file]")
                   (displayln "  Start interactive REPL, optionally loading a file.")]
    [("llm")       (displayln "Usage: hence llm [spl|dfl]")
                   (displayln "  Output format reference for LLMs. Default: spl")]
    [("whoami")    (displayln "Usage: hence whoami [--json]")
                   (displayln "  Show this agent's Ed25519 public key identifier.")]
    [("info")      (displayln "Usage: hence info <file> [--json]")
                   (displayln "  Show plan metadata from (meta plan ...) block.")]
    [("init")      (displayln "Usage: hence init <file.spl>")
                   (displayln "  Create a new plan file from template.")]
    [("skill")     (displayln "Usage: hence skill init")
                   (displayln "  Install Claude Code skill to .claude/skills/hence/SKILL.md")]
    [else          (printf "Unknown command: ~a~n" cmd)
                   (displayln "Use 'hence help' for full usage.")
                   (exit 1)]))

(define (cmd-llm [format "spl"])
  "Output format reference for LLMs (spl or dfl)"
  (case format
    [("dfl") (cmd-llm-dfl)]
    [else (cmd-llm-spl)]))

(define (cmd-llm-spl)
  "Output Spindle Lisp format reference for LLMs"
  (display #<<END
# Spindle Lisp (SPL) Format Reference for LLM Plan Generation

Spindle Lisp is a LISP-based DSL for defeasible logic. Use `.spl` extension.

## Grammar Overview

```
statement    ::= fact | rule | prefer | meta | import | provide | claims
fact         ::= (given atom arg*)
               | (given predicate)
rule         ::= (always body head)          ; strict rule
               | (always label body head)    ; labeled strict rule
               | (normally body head)        ; defeasible rule
               | (normally label body head)  ; labeled defeasible rule
               | (except body head)          ; defeater
               | (except label body head)    ; labeled defeater
prefer       ::= (prefer label label+)
meta         ::= (meta label property+)
claims       ::= (claims source meta* statement+)
source       ::= IDENTIFIER LOCALNAME        ; e.g., agent:coder (no space)
literal      ::= atom | (atom arg*) | (not literal) | modal | temporal
modal        ::= (must literal) | (may literal) | (forbidden literal)
temporal     ::= (during literal start end) | allen-relation
allen        ::= (before|after|meets|... ?t1 ?t2)
body/head    ::= literal | (and literal+)
variable     ::= ?name
```

## Quickstart: Minimal Working Plan

Create a plan with `hence init plan.spl`, or write one manually:
```lisp
(given agent-coder-available)
(given task-setup)
(given task-api)
(given no-deps-setup)

(normally r-ready-setup (and task-setup no-deps-setup) ready-setup)
(normally r-ready-api (and task-api completed-setup) ready-api)

(normally r-assign-setup (and ready-setup agent-coder-available) assign-to-setup-coder)
(normally r-assign-api (and ready-api agent-coder-available) assign-to-api-coder)
```

Then run:
```bash
export HENCE_AGENT=coder          # Set default agent (optional)
hence board plan.spl              # See task board
hence next plan.spl               # See next actions: assign-to-setup-coder
hence claim plan.spl setup        # Start working on setup
hence complete plan.spl setup     # Mark done → api becomes ready
hence next plan.spl               # Now shows: assign-to-api-coder
```

## Comments

Use semicolon for comments:
```lisp
; Full line comment
(given bird)  ; inline comment
```

## Facts

```lisp
;; Unary facts
(given bird)
(given penguin)

;; Relations (flat, no extra parens)
(given employed alice acme)
(given parent alice bob)
```

## Rules

```lisp
;; Strict rule: if body then head (cannot be defeated)
(always bird animal)
(always r1 bird animal)          ; labeled

;; Defeasible rule: if body then typically head
(normally bird flies)
(normally r1 bird flies)         ; labeled

;; Defeater: body blocks head (doesn't conclude, only blocks)
(except broken-wing flies)
(except d1 broken-wing flies)    ; labeled
```

## Negation

```lisp
(not flies)
(not (loves john mary))

;; In rules
(normally penguin (not flies))
```

## Conjunction

Use `and` for multiple conditions:
```lisp
(normally (and bird healthy) flies)
(normally (and (parent ?x ?y) (ancestor ?y ?z)) (ancestor ?x ?z))
```

## Variables

Variables start with `?`:
```lisp
(normally (parent ?x ?y) (ancestor ?x ?y))
(normally (employed ?x ?company) (pays ?company ?x))

;; Wildcard (matches anything)
_
```

## Superiority

First label beats subsequent:
```lisp
(prefer r2 r1)           ; r2 > r1
(prefer r3 r2 r1)        ; r3 > r2 > r1
```

## Modal Operators

```lisp
(must pay)               ; obligation
(may access)             ; permission
(forbidden enter)        ; prohibition

;; In rules
(normally (signed-contract ?x ?y) (must (pay ?x ?y)))
(normally member (may access))
```

## Temporal

```lisp
;; during literal start end
(given (during bird 1 10))
(given (during (employed alice acme) (moment 2020) (moment 2023)))

;; Time expressions
(moment 2024)                          ; year only
(moment 2024 6 15)                     ; year month day
(moment 2024 6 15 14 30 0 "UTC")       ; full timestamp
(moment "2024-06-15T14:30:00Z")        ; ISO 8601 string
inf                                    ; positive infinity
-inf                                   ; negative infinity

;; In rules
(normally (during bird ?t) (during flies ?t))
```

## Allen Interval Relations

All 13 Allen interval relations for temporal reasoning:

```lisp
;; Basic relations
(before ?t1 ?t2)       ; t1 ends before t2 starts
(after ?t1 ?t2)        ; t1 starts after t2 ends (inverse of before)
(meets ?t1 ?t2)        ; t1 ends exactly when t2 starts
(met-by ?t1 ?t2)       ; t1 starts exactly when t2 ends (inverse of meets)

;; Overlap relations
(overlaps ?t1 ?t2)     ; t1 starts before t2, ends during t2
(overlapped-by ?t1 ?t2) ; t2 starts before t1, ends during t1

;; Containment relations
(contains ?t1 ?t2)     ; t1 strictly contains t2
(within ?t1 ?t2)       ; t1 is strictly within t2 (inverse of contains)

;; Boundary-sharing relations
(starts ?t1 ?t2)       ; t1 and t2 start together, t1 ends first
(started-by ?t1 ?t2)   ; t1 and t2 start together, t2 ends first
(finishes ?t1 ?t2)     ; t1 starts after t2, both end together
(finished-by ?t1 ?t2)  ; t2 starts after t1, both end together
(equals ?t1 ?t2)       ; t1 and t2 have same start and end
```

Example in rules:
```lisp
(normally (and (during event1 ?t1) (during event2 ?t2) (before ?t1 ?t2))
          event1-precedes-event2)
```

## Metadata

```lisp
(meta r1 (confidence 0.9))
(meta r1
  (description "Birds normally fly")
  (source "ornithology-handbook")
  (confidence 0.85))
```

## Plan Metadata

Plans SHOULD include a `(meta plan ...)` block at the top with standardized properties.
This is queryable via `hence info <file>`.

```lisp
(meta plan
  (id "IMPL-014")
  (title "User Authentication Implementation")
  (version "1.0.0")
  (status "active")
  (created "2026-02-14")
  (updated "2026-02-14")
  (author "agent:architect")
  (spec "SPEC-014")
  (description "Implementation plan for user auth"))
```

Standard properties:

| Property | Purpose | Example |
|----------|---------|---------|
| `id` | Document identifier | `"IMPL-014"` |
| `title` | Human-readable title | `"Auth Implementation"` |
| `version` | Plan version | `"1.0.0"` |
| `status` | Lifecycle state: draft, active, completed, archived | `"active"` |
| `created` | Creation date (ISO 8601) | `"2026-02-14"` |
| `updated` | Last modified date | `"2026-02-14"` |
| `author` | Creator identity | `"agent:architect"` |
| `spec` | Traces to upstream specification | `"SPEC-014"` |
| `description` | Summary of the plan's purpose | `"..."` |

Additional properties are allowed and will be shown by `hence info`.

## Import/Provide

```lisp
(import "path/to/file.spl")
(import "module.spl" as m)

(provide bird flies r1 r2)    ; specific items
(provide all)                  ; everything
(provide conclusions)          ; computed results only
```

## Claims (Source Attribution)

Wrap statements with source identity and timestamp for audit trails:

```lisp
(claims agent:coder
  :at "2026-01-21T14:30:00Z"
  :note "Completing auth task"

  (given completed-auth))

(claims agent:security
  :at "2026-01-21T15:00:00Z"
  :note "Security review findings"

  (given security-reviewed)
  (normally r-sec-ok security-reviewed security-approved)
  (except d-vuln found-vulnerability (not security-approved)))
```

Source format: `category:name` (e.g., `agent:coder`, `system:policy`)

Metadata attributes:
- `:at` - ISO 8601 timestamp
- `:note` - Human-readable description
- `:sig` - Optional signature

## Plan Pattern Example

```lisp
;; 0. Plan metadata
(meta plan
  (title "Auth Sprint")
  (status "active"))

;; 1. Agent availability
(given agent-coder-available)
(given agent-security-available)

;; 2. Tasks
(given task-auth)
(given task-tests)

;; 3. Task properties
(given no-deps-auth)
(given security-sensitive-auth)

;; 4. Readiness rules
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)

(normally r-ready-tests
  (and task-tests completed-auth)
  ready-tests)

;; 5. Assignment rules (format: assign-to-TASK-AGENT)
(normally r-assign-coder
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)

(normally r-assign-security
  (and ready-auth security-sensitive-auth agent-security-available)
  assign-to-auth-security)

;; 6. Superiority (security overrides default)
(prefer r-assign-security r-assign-coder)

;; 7. Metadata
(meta r-assign-security
  (description "Security-sensitive tasks require security agent")
  (justification "Per security policy section 3.2"))
```

## Naming Conventions (kebab-case)

| Prefix | Purpose | Example |
|--------|---------|---------|
| `task-` | Task identifiers | `task-auth` |
| `ready-` | Task readiness | `ready-auth` |
| `completed-` | Task completion | `completed-auth` |
| `blocked-` | Blocked tasks | `blocked-auth` |
| `unblocked-` | Unblocked tasks | `unblocked-auth` |
| `assign-to-` | Task assignment | `assign-to-auth-coder` |
| `agent-` | Agent identifiers | `agent-coder-available` |
| `discovered-` | Findings during execution | `discovered-api-deprecated` |
| `decided-` | Decisions made | `decided-use-redis` |
| `verified-` | Validations | `verified-auth-works` |

Note: DFL format uses `assignTo_TASK_AGENT` (underscores). Both conventions work with `hence next`.

## Blocked Tasks Pattern (Chain Cancellation)

The `hence block` and `hence unblock` commands use a **chain cancellation pattern** to support
block/unblock/block cycles correctly in defeasible logic.

### How It Works

Each block/unblock action:
1. Adds a versioned fact (`block-v1-auth`, `unblock-v2-auth`, etc.)
2. Derives conclusion through an intermediate state (`state-blocked-v1-auth`)
3. When cycling, cancels the previous opposite action's state

### Example: Block → Unblock → Block Cycle

```lisp
;; v1: Block (via CLI: hence block plan.spl auth "reason" --agent pm)
(given block-v1-auth)
(normally r-state-v1-auth block-v1-auth state-blocked-v1-auth)
(normally r-chain-v1-auth state-blocked-v1-auth blocked-auth)
;; Result: blocked-auth is +d (provable)

;; v2: Unblock (via CLI: hence unblock plan.spl auth --agent pm)
(given unblock-v2-auth)
(normally r-state-v2-auth unblock-v2-auth state-unblocked-v2-auth)
(normally r-cancel-v1-auth unblock-v2-auth (not state-blocked-v1-auth))
(prefer r-cancel-v1-auth r-state-v1-auth)  ; cancels v1's state
(normally r-unblocked-v2-auth unblock-v2-auth (not blocked-auth))
(prefer r-unblocked-v2-auth r-chain-v1-auth)  ; beats v1's chain
;; Result: blocked-auth is -d (refuted)

;; v3: Block again (via CLI: hence block plan.spl auth "new reason" --agent pm)
(given block-v3-auth)
(normally r-state-v3-auth block-v3-auth state-blocked-v3-auth)
(normally r-chain-v3-auth state-blocked-v3-auth blocked-auth)
(normally r-cancel-v2-auth block-v3-auth (not state-unblocked-v2-auth))
(prefer r-cancel-v2-auth r-state-v2-auth)  ; cancels v2's state
(prefer r-chain-v3-auth r-unblocked-v2-auth)  ; beats v2's unblocked
;; Result: blocked-auth is +d (provable again)
```

### Why Chain Cancellation?

Simple superiority chains don't work in defeasible logic due to "team defeat" semantics.
When multiple rules support a conclusion, ALL must beat opposition rules.
Chain cancellation avoids this by ensuring old rules' intermediate states are negated.

## Claimed Tasks Pattern (Chain Cancellation)

The `hence claim` and `hence unclaim` commands use the same chain cancellation pattern.

```bash
hence claim plan.spl auth --agent dev      # Claim task (v1)
hence unclaim plan.spl auth --agent dev    # Unclaim task (v2)
hence claim plan.spl auth --agent dev      # Re-claim task (v3)
```

Each claim adds versioned facts and derives `claimed-TASK` through an intermediate state.
Unclaim cancels the claim's state and derives `(not claimed-TASK)`.

## Workflow

```bash
hence status plan.spl                          # show conclusions
hence next plan.spl                            # see available actions
hence board plan.spl --tree                    # dependency tree view
hence complete plan.spl auth --agent coder     # mark task done
hence claim plan.spl auth --agent dev          # claim/start task
hence unclaim plan.spl auth --agent dev        # unclaim/release task
hence block plan.spl api "needs review" --agent pm  # block task
hence unblock plan.spl api --agent pm          # unblock task
hence assert plan.spl '(given found-bug)' --agent qa  # add discovery
hence explain plan.spl ready-auth              # show derivation
hence why-not plan.spl ready-tests             # debug missing conclusions
hence repl plan.spl                            # interactive REPL
```

## Conclusions

- `+D lit` - definitely provable (strict rules)
- `+d lit` - defeasibly provable (can be defeated but wasn't)
- `-D lit` - definitely not provable
- `-d lit` - defeasibly not provable
END
))

(define (cmd-llm-dfl)
  "Output DFL format reference for LLMs"
  (display #<<END
# DFL Format Reference for LLM Plan Generation

## Grammar

```
theory       ::= import* statement*
import       ::= '@import' PATH '.'
               | '@import' PATH 'as' PREFIX '.'
statement    ::= annotated? (fact | rule | superiority)
annotated    ::= '---' annotation* '---'
annotation   ::= KEY ':' VALUE
               | '@id' ':' URI

fact         ::= LABEL ':' '>>' LITERAL
rule         ::= LABEL ':' body ARROW head
body         ::= LITERAL (',' LITERAL)*
head         ::= LITERAL
superiority  ::= LABEL '>' LABEL

ARROW        ::= '->'   # strict (cannot be defeated)
               | '=>'   # defeasible (can be overridden)
               | '~>'   # defeater (blocks but doesn't conclude)

LITERAL      ::= ATOM | '¬' ATOM
ATOM         ::= [a-zA-Z][a-zA-Z0-9_]*
LABEL        ::= [a-zA-Z][a-zA-Z0-9_]*
KEY          ::= IDENTIFIER | PREFIXED_NAME
PREFIXED_NAME::= PREFIX ':' LOCAL_NAME
```

## Comments

Use `#` for single-line comments. Everything after `#` to end of line is ignored:
```dfl
# This is a comment
f1: >> task_auth  # inline comment after a statement
```

## Propositional Logic

Spindle is propositional. Use naming conventions for structure:
- `task_auth`, `task_models` (not `task(auth)`)
- `ready_auth`, `completed_auth`
- `assignTo_auth_security` (task_agent)
- `depends_tests_on_auth`

## Rule Types

```dfl
# Fact: unconditional truth
f1: >> task_auth

# Strict rule: if body then head (cannot be defeated)
r1: a, b -> c

# Defeasible rule: if body then typically head (can be overridden)
r2: a, b => c

# Defeater: if body then block head (doesn't conclude, only blocks)
d1: blocked_x ~> ¬ready_x
```

## Semantic Annotations

Annotate rules with metadata for explainability:
```dfl
---
@id: :security-assignment-rule
description: "Security-sensitive tasks require security agent"
dc:source: "policy/security-guidelines.md"
confidence: 0.95
justification: "Per security policy section 3.2"
---
r20: ready_auth, security_sensitive, agent_security => assignTo_security
```

Common annotation keys:
- `description` - human-readable explanation of the rule
- `dc:source` - provenance (where the rule comes from)
- `confidence` - numeric confidence level (0.0-1.0)
- `justification` - reasoning for why rule exists
- `@id` - unique URI identifier for the rule

Annotations appear in `hence explain` output.

## Superiority with Annotations

```dfl
---
justification: "Security expertise required for sensitive data"
---
r20 > r10
```

## Import

Import conclusions from other files as facts:
```dfl
@import "./agents.dfl" .
@import "./common.dfl" as common .
```
Note: @import must be first (before comments).

## Plan Pattern

```dfl
# 1. Agent availability
f1: >> agent_coder_available
f2: >> agent_security_available

# 2. Tasks
f10: >> task_auth
f11: >> task_tests

# 3. Task properties
f20: >> no_deps_auth
f21: >> security_sensitive_auth

# 4. Readiness rules
---
description: "Auth task ready when no dependencies"
---
r30: task_auth, no_deps_auth => ready_auth

---
description: "Tests ready after auth complete"
---
r31: task_tests, completed_auth => ready_tests

# 5. Assignment rules with annotations
---
description: "Default: coder handles auth"
---
r40: ready_auth, agent_coder_available => assignTo_auth_coder

---
description: "Security agent handles sensitive auth"
justification: "Security policy requires specialized review"
---
r41: ready_auth, security_sensitive_auth, agent_security_available => assignTo_auth_security

# 6. Superiority
---
justification: "Security expertise takes precedence"
---
r41 > r40
```

## Discoveries (assert command)

Agents can assert discoveries during execution using `hence assert`:

```bash
hence assert plan.dfl 'f1: >> discovered_api_deprecated' --agent coder
hence assert plan.dfl 'r1: found_bug => needs_fix' --agent coder
hence assert plan.dfl 'd1: security_risk ~> ¬ready_deploy' --task deploy
```

Discoveries support full DFL power: facts, rules, defeaters, superiority.
Auto-generated metadata includes timestamp and unique ID.

### Naming Conventions (recommended)

Use prefixes for discoverability and cross-agent coordination:

| Prefix | Purpose | Example |
|--------|---------|---------|
| `discovered_` | Findings during execution | `discovered_api_deprecated` |
| `decided_` | Design decisions made | `decided_use_redis` |
| `blocked_by_` | Blockers identified | `blocked_by_missing_creds` |
| `requires_` | Prerequisites found | `requires_api_key` |
| `verified_` | Validations passed | `verified_auth_works` |
| `failed_` | Failures observed | `failed_integration_test` |
| `observed_` | Environment state | `observed_high_latency` |

### Discovery Rules

Plan authors can write rules that react to discovery patterns:

```dfl
# React to any security discovery
r_security_review: discovered_security_issue => needs_security_review

# Block deployment on unresolved blockers
d_block_deploy: blocked_by_missing_creds ~> ¬ready_deploy

# Unlock next phase when verification passes
r_ready_next: verified_auth_works, completed_auth => ready_integration
```

### Blocker/Unblocker Pattern

Facts (`>>`) are definitely provable and cannot be defeated. To create
blockers that can be unblocked, use an intermediate derived literal:

```dfl
# WRONG: Trying to defeat a fact doesn't work
f1: >> discovered_vulnerability           # Fact - cannot be defeated
d_block: discovered_vulnerability ~> ¬ready_deploy
d_unblock: fixed ~> ¬discovered_vulnerability  # Won't work!

# RIGHT: Use intermediate literal that CAN be defeated
r_has_vuln: discovered_vulnerability => has_active_vulnerability
d_block: has_active_vulnerability ~> ¬ready_deploy
d_unblock: verified_fix => ¬has_active_vulnerability  # Defeats the rule

# ALSO RIGHT: Strict rule overrides defeaters
r_force: task_deploy, deps_met, verified_fix -> ready_deploy  # +D wins
```

This preserves the discovery as an audit trail while allowing its effect
to be defeated when resolved.

## Workflow

1. `hence next plan.dfl` - see available actions
2. `hence complete plan.dfl auth` - mark task done (adds `completed_auth`)
3. `hence explain plan.dfl ready_auth` - show derivation with annotations
4. `hence why-not plan.dfl ready_tests` - debug missing conclusions
5. `hence require plan.dfl ready_tests` - what facts needed? (abduction)

## Trust-Weighted Reasoning

Trust-weighted reasoning allows conclusions to have trust degrees based on
the credibility of their sources. Use `--trust` flag with status command:

```bash
hence status plan.dfl --trust              # Show weighted conclusions
hence status plan.dfl --trust --policy trust.dfl  # Use separate trust policy
```

Trust policies define source trust values using special predicates:
- `trusts(source, degree)` - Set trust value (0.0 to 1.0) for a source
- `threshold(action, degree)` - Set minimum trust for an action

## Temporal Queries

Query conclusions that were active at a specific time:

```bash
hence status plan.dfl --at now             # Conclusions active now
hence status plan.dfl --at 2026-01-20T10:00:00  # At specific time
```

## File Format Support

Hence now supports both DFL and SPL (Spindle Lisp) formats:
- `.dfl` files - Standard defeasible logic format
- `.spl` files - S-expression based Spindle Lisp format

The format is auto-detected from the file extension.

## Conclusions

- `+D lit` - definitely provable (strict rules)
- `+d lit` - defeasibly provable (can be defeated but wasn't)
- `-D lit` - definitely not provable
- `-d lit` - defeasibly not provable
END
))

;; ============================================================================
;; Info Command - Show plan metadata
;; ============================================================================

(define (cmd-info file #:format [fmt 'human])
  "Show plan-level metadata from (meta plan ...) block."
  (define meta-cache (build-ast-meta-cache file))
  (define plan-meta (hash-ref meta-cache "plan" #f))
  (cond
    [(not plan-meta)
     (case fmt
       [(json) (displayln (jsexpr->string (hasheq 'plan #f)))]
       [else   (displayln "No plan metadata found.")
               (displayln "Add (meta plan (title \"...\") ...) to the plan file.")])]
    [else
     (case fmt
       [(json) (displayln (jsexpr->string (hasheq 'plan plan-meta)))]
       [else
        (define (show key label)
          (define v (hash-ref plan-meta key #f))
          (when v (printf "  ~a: ~a~n" label v)))
        (displayln "Plan:")
        (show 'title "Title")
        (show 'id "ID")
        (show 'version "Version")
        (show 'status "Status")
        (show 'created "Created")
        (show 'updated "Updated")
        (show 'author "Author")
        (show 'spec "Spec")
        (show 'description "Description")
        ;; Show any extra keys not in the standard set
        (for ([(k v) (in-hash plan-meta)])
          (unless (member k '(title id version status created updated author spec description))
            (printf "  ~a: ~a~n" k v)))])]))

;; ============================================================================
;; Whoami Command - Show cryptographic identity
;; ============================================================================

(define (cmd-whoami #:format [fmt 'text])
  "Show this agent's Ed25519 public key identifier."
  (define priv-key (load-or-create-identity!))
  (define pub-id (get-public-key-id priv-key))
  (case fmt
    [(json) (displayln (jsexpr->string (hasheq 'publicKey pub-id)))]
    [else   (displayln pub-id)]))

;; ============================================================================
;; Init Command - Create new plan from template
;; ============================================================================

(define (cmd-init filename)
  "Create a new plan file from template."
  (when (file-exists? filename)
    (printf "Error: ~a already exists.~n" filename)
    (exit 1))
  ;; Derive title from filename
  (define basename (path->string (file-name-from-path (string->path filename))))
  (define name-no-ext (regexp-replace #rx"\\.spl$" basename ""))
  (define title (string-join
                 (map string-titlecase (string-split name-no-ext "-"))
                 " "))
  ;; Format today's date
  (define d (current-date))
  (define today (format "~a-~a-~a"
                        (date-year d)
                        (~a (date-month d) #:min-width 2 #:pad-string "0" #:align 'right)
                        (~a (date-day d) #:min-width 2 #:pad-string "0" #:align 'right)))
  ;; Write template
  (define content
    (format "; =============================================================================\n; ~a\n; =============================================================================\n\n(meta plan\n  (title ~s)\n  (status \"draft\")\n  (created ~s))\n\n; --- AGENTS ---\n(given agent-available)\n\n; --- TASKS ---\n; (given task-example)\n; (given no-deps-example)\n\n; --- READINESS ---\n; (normally r-ready-example\n;   (and task-example no-deps-example)\n;   ready-example)\n\n; --- ASSIGNMENTS ---\n; (normally r-assign-example\n;   (and ready-example agent-available)\n;   assign-to-example-agent)\n"
            title title today))
  (display-to-file content filename)
  (printf "Created plan: ~a~n" filename))

;; ============================================================================
;; Skill Init Command - Install Claude Code skill
;; ============================================================================

(define skill-content #<<SKILLEND
---
name: hence
description: This skill should be used when the user asks to "coordinate tasks",
  "create a plan", "manage agents", "use hence", "track task progress",
  mentions "SPL", "defeasible logic", "hence.run", "multi-agent coordination",
  or needs to write, query, or manage task plans for LLM agent workflows.
version: 0.4.2
---

# Hence — Defeasible Logic Task Coordination

Hence is a CLI for multi-agent task coordination using defeasible logic. It lets you write plans as logical rules, then query the engine to determine what tasks are ready, who should work on them, and what to do next.

## Installation

```bash
curl -fsSL https://hence.run/install.sh | bash
```

## Agent Workflow

The core loop for an agent working with a hence plan:

```bash
export HENCE_AGENT=me             # Set once, used by all commands
hence whoami                      # 0. Know your cryptographic identity
hence info plan.spl               # 1. Read plan metadata
hence board plan.spl              # 2. See full task board
hence next plan.spl               # 3. Find tasks assigned to me (uses HENCE_AGENT)
hence claim plan.spl mytask       # 4. Claim a task
# ... do the work ...
hence assert plan.spl '(given discovered-something)'  # 5. Record findings
hence complete plan.spl mytask    # 6. Mark done
hence next plan.spl               # 7. Check what unlocked
```

**Tip:** Set `HENCE_AGENT` to avoid passing `--agent` on every command. Explicit `--agent` always overrides.

## Command Reference

### Setup

| Command | Description |
|---------|-------------|
| `hence init <file.spl>` | Create a new plan from template |

### Core Commands

| Command | Description |
|---------|-------------|
| `hence next <file> [--agent NAME] [--json]` | Show next available actions |
| `hence status <file> [--trust] [--at TIME] [--json]` | Show all conclusions |
| `hence board <file> [--agent NAME] [-v] [--tree] [--dag] [--json]` | Task board view |
| `hence assign <file> [--agent NAME] [--json]` | Show task assignments |

### Task Lifecycle

| Command | Description |
|---------|-------------|
| `hence claim <file> <task> --agent <name>` | Claim/start a task |
| `hence unclaim <file> <task> --agent <name>` | Release a claimed task |
| `hence complete <file> <task> [--agent NAME]` | Mark task completed |
| `hence block <file> <task> <reason> --agent <name>` | Block a task |
| `hence unblock <file> <task> --agent <name>` | Unblock a task |
| `hence assert <file> <spl> --agent <name> [--task TASK]` | Assert new facts/rules |

### Explanation Commands

| Command | Description |
|---------|-------------|
| `hence explain <file> <literal> [--json]` | Show proof/derivation for a conclusion |
| `hence why-not <file> <literal> [--json]` | Debug why something isn't provable |
| `hence require <file> <literal> [-v] [--assume FACTS]` | Abduction: what facts are needed? |
| `hence what-if <file> <facts...> [--json]` | Hypothetical: what changes if we add facts? |
| `hence describe <file> <labels...> [--json]` | Show rule/fact definitions and metadata |

### Identity & Plan Info

| Command | Description |
|---------|-------------|
| `hence whoami [--json]` | Show this agent's Ed25519 public key |
| `hence info <file> [--json]` | Show plan metadata from `(meta plan ...)` |

### Other Commands

| Command | Description |
|---------|-------------|
| `hence validate <file> [--strict] [--json]` | Check plan for errors/warnings |
| `hence trace <file>` | Full reasoning trace |
| `hence repl [file]` | Interactive REPL |
| `hence llm [spl\|dfl]` | Output format reference for LLMs |

## hence.run — Remote Plans

Plans can be hosted at hence.run for shared coordination:

```bash
hence board hence.run/owner/plan        # View remote board
hence next hence.run/owner/plan         # Next actions from remote plan
hence claim hence.run/owner/plan task --agent me   # Claim on remote
hence complete hence.run/owner/plan task --agent me
hence assert hence.run/owner/plan '(given fact)' --agent me
```

## Full SPL Reference

Spindle Lisp is a LISP-based DSL for defeasible logic. Use `.spl` extension.

### Grammar Overview

```
statement    ::= fact | rule | prefer | meta | import | provide | claims
fact         ::= (given atom arg*)
               | (given predicate)
rule         ::= (always body head)          ; strict rule
               | (always label body head)    ; labeled strict rule
               | (normally body head)        ; defeasible rule
               | (normally label body head)  ; labeled defeasible rule
               | (except body head)          ; defeater
               | (except label body head)    ; labeled defeater
prefer       ::= (prefer label label+)
meta         ::= (meta label property+)
claims       ::= (claims source meta* statement+)
source       ::= IDENTIFIER LOCALNAME        ; e.g., agent:coder (no space)
literal      ::= atom | (atom arg*) | (not literal) | modal | temporal
modal        ::= (must literal) | (may literal) | (forbidden literal)
temporal     ::= (during literal start end) | allen-relation
allen        ::= (before|after|meets|... ?t1 ?t2)
body/head    ::= literal | (and literal+)
variable     ::= ?name
```

### Facts

```lisp
;; Unary facts
(given bird)
(given penguin)

;; Relations (flat, no extra parens)
(given employed alice acme)
(given parent alice bob)
```

### Rules

```lisp
;; Strict rule: if body then head (cannot be defeated)
(always bird animal)
(always r1 bird animal)          ; labeled

;; Defeasible rule: if body then typically head
(normally bird flies)
(normally r1 bird flies)         ; labeled

;; Defeater: body blocks head (doesn't conclude, only blocks)
(except broken-wing flies)
(except d1 broken-wing flies)    ; labeled
```

### Negation

```lisp
(not flies)
(not (loves john mary))

;; In rules
(normally penguin (not flies))
```

### Conjunction

Use `and` for multiple conditions:
```lisp
(normally (and bird healthy) flies)
(normally (and (parent ?x ?y) (ancestor ?y ?z)) (ancestor ?x ?z))
```

### Variables

Variables start with `?`:
```lisp
(normally (parent ?x ?y) (ancestor ?x ?y))
(normally (employed ?x ?company) (pays ?company ?x))

;; Wildcard (matches anything)
_
```

### Superiority

First label beats subsequent:
```lisp
(prefer r2 r1)           ; r2 > r1
(prefer r3 r2 r1)        ; r3 > r2 > r1
```

### Modal Operators

```lisp
(must pay)               ; obligation
(may access)             ; permission
(forbidden enter)        ; prohibition

;; In rules
(normally (signed-contract ?x ?y) (must (pay ?x ?y)))
(normally member (may access))
```

### Temporal

```lisp
;; during literal start end
(given (during bird 1 10))
(given (during (employed alice acme) (moment 2020) (moment 2023)))

;; Time expressions
(moment 2024)                          ; year only
(moment 2024 6 15)                     ; year month day
(moment 2024 6 15 14 30 0 "UTC")       ; full timestamp
(moment "2024-06-15T14:30:00Z")        ; ISO 8601 string
inf                                    ; positive infinity
-inf                                   ; negative infinity

;; In rules
(normally (during bird ?t) (during flies ?t))
```

### Metadata

```lisp
(meta r1 (confidence 0.9))
(meta r1
  (description "Birds normally fly")
  (source "ornithology-handbook")
  (confidence 0.85))
```

### Plan Metadata

Plans SHOULD include a `(meta plan ...)` block at the top with standardized properties.
This is queryable via `hence info <file>`.

```lisp
(meta plan
  (id "IMPL-014")
  (title "User Authentication Implementation")
  (version "1.0.0")
  (status "active")
  (created "2026-02-14")
  (updated "2026-02-14")
  (author "agent:architect")
  (spec "SPEC-014")
  (description "Implementation plan for user auth"))
```

Standard properties:

| Property | Purpose | Example |
|----------|---------|---------|
| `id` | Document identifier | `"IMPL-014"` |
| `title` | Human-readable title | `"Auth Implementation"` |
| `version` | Plan version | `"1.0.0"` |
| `status` | Lifecycle state: draft, active, completed, archived | `"active"` |
| `created` | Creation date (ISO 8601) | `"2026-02-14"` |
| `updated` | Last modified date | `"2026-02-14"` |
| `author` | Creator identity | `"agent:architect"` |
| `spec` | Traces to upstream specification | `"SPEC-014"` |
| `description` | Summary of the plan's purpose | `"..."` |

Additional properties are allowed and will be shown by `hence info`.

### Import/Provide

```lisp
(import "path/to/file.spl")
(import "module.spl" as m)

(provide bird flies r1 r2)    ; specific items
(provide all)                  ; everything
(provide conclusions)          ; computed results only
```

### Claims (Source Attribution)

Wrap statements with source identity and timestamp for audit trails:

```lisp
(claims agent:coder
  :at "2026-01-21T14:30:00Z"
  :note "Completing auth task"

  (given completed-auth))

(claims agent:security
  :at "2026-01-21T15:00:00Z"
  :note "Security review findings"

  (given security-reviewed)
  (normally r-sec-ok security-reviewed security-approved)
  (except d-vuln found-vulnerability (not security-approved)))
```

Source format: `category:name` (e.g., `agent:coder`, `system:policy`)

Metadata attributes:
- `:at` - ISO 8601 timestamp
- `:note` - Human-readable description
- `:sig` - Optional signature

## Plan Pattern Example

```lisp
;; 0. Plan metadata
(meta plan
  (title "Auth Sprint")
  (status "active"))

;; 1. Agent availability
(given agent-coder-available)
(given agent-security-available)

;; 2. Tasks
(given task-auth)
(given task-tests)

;; 3. Task properties
(given no-deps-auth)
(given security-sensitive-auth)

;; 4. Readiness rules
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)

(normally r-ready-tests
  (and task-tests completed-auth)
  ready-tests)

;; 5. Assignment rules (format: assign-to-TASK-AGENT)
(normally r-assign-coder
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)

(normally r-assign-security
  (and ready-auth security-sensitive-auth agent-security-available)
  assign-to-auth-security)

;; 6. Superiority (security overrides default)
(prefer r-assign-security r-assign-coder)

;; 7. Metadata
(meta r-assign-security
  (description "Security-sensitive tasks require security agent")
  (justification "Per security policy section 3.2"))
```

## Naming Conventions (kebab-case)

| Prefix | Purpose | Example |
|--------|---------|---------|
| `task-` | Task identifiers | `task-auth` |
| `ready-` | Task readiness | `ready-auth` |
| `completed-` | Task completion | `completed-auth` |
| `blocked-` | Blocked tasks | `blocked-auth` |
| `unblocked-` | Unblocked tasks | `unblocked-auth` |
| `assign-to-` | Task assignment | `assign-to-auth-coder` |
| `agent-` | Agent identifiers | `agent-coder-available` |
| `discovered-` | Findings during execution | `discovered-api-deprecated` |
| `decided-` | Decisions made | `decided-use-redis` |
| `verified-` | Validations | `verified-auth-works` |

Note: DFL format uses `assignTo_TASK_AGENT` (underscores). Both conventions work with `hence next`.

## Explanation Commands

- `hence explain <file> <literal>` — Shows the full proof tree for how a conclusion was derived, including which rules fired and what facts supported them.
- `hence why-not <file> <literal>` — Explains why a literal is NOT provable. Shows missing preconditions, defeated rules, or unsatisfied dependencies.
- `hence require <file> <literal>` — Abductive reasoning: determines what minimal set of facts would need to be true for the literal to become provable.
- `hence what-if <file> <facts...>` — Hypothetical reasoning: shows what conclusions would change if the given facts were added to the theory.

## Conclusions

Proof status notation:
- `+D lit` - definitely provable (strict rules)
- `+d lit` - defeasibly provable (can be defeated but wasn't)
- `-D lit` - definitely not provable
- `-d lit` - defeasibly not provable
SKILLEND
)

(define (cmd-skill-init)
  (define dir ".claude/skills/hence")
  (make-directory* dir)
  (define path (build-path dir "SKILL.md"))
  (call-with-output-file path
    (lambda (out)
      (display skill-content out))
    #:exists 'replace)
  (printf "Installed Claude Code skill to ~a\n" path))

;; ============================================================================
;; REPL Command - Interactive reasoning shell
;; ============================================================================

;; SPL keywords that indicate a theory statement
(define spl-keywords '(given normally always except prefer claims))

;; Check if an s-expression is an SPL statement
(define (spl-statement? expr)
  (and (list? expr)
       (not (null? expr))
       (memq (car expr) spl-keywords)))

;; Buffer for interactive theory building
(define repl-theory-buffer (make-parameter '()))

;; Rebuild theory from buffer (with grounding for variable support)
(define (rebuild-interactive-theory)
  (define statements (reverse (repl-theory-buffer)))
  (when (not (null? statements))
    (define spl-text (string-join (map (λ (s) (format "~a" s)) statements) "\n"))
    (with-handlers ([exn:fail? (λ (e)
                                  (printf "Error rebuilding theory: ~a\n" (exn-message e))
                                  #f)])
      ;; Parse SPL text
      (define-values (ast errors) (lang:parse-spl-string spl-text))
      (if (null? errors)
          (let* ([theory (lang:spl-ast-to-theory ast)]
                 ;; Ground the theory for variable support
                 [grounded (lang:ground-theory theory)]
                 ;; Reason and create entry
                 [conclusions (reason grounded)]
                 [tref (repl:theory-ref "interactive" (format "~a" (current-seconds)))]
                 [entry (hasheq 'theory grounded
                                'ref tref
                                'conclusions conclusions)])
            ;; Store in loaded theories
            (hash-set! (repl:loaded-theories) "interactive" entry)
            (repl:current-theory-name "interactive")
            ;; Count elements
            (define rules (theory-all-rules grounded))
            (define facts (filter (λ (r) (eq? (rule-rule-type r) RULE-TYPE-FACT)) rules))
            (define non-facts (filter (λ (r) (not (eq? (rule-rule-type r) RULE-TYPE-FACT))) rules))
            (printf "Theory loaded: interactive (~a facts, ~a rules, ~a superiorities)\n"
                    (length facts) (length non-facts) (length (theory-superiorities grounded)))
            #t)
          (begin
            (printf "Parse errors: ~a\n" errors)
            #f)))))

(define (cmd-repl [file #f])
  "Start an interactive REPL for defeasible reasoning"
  (displayln "Hence Interactive REPL")
  (displayln "Type (help) for available commands, (quit) to exit.")
  (displayln "Enter SPL statements directly: (given fact), (normally label body head), etc.\n")

  ;; Reset interactive theory buffer
  (repl-theory-buffer '())

  ;; Load initial file if provided
  (when file
    (with-handlers ([exn:fail? (λ (e)
                                  (printf "Warning: Could not load ~a: ~a\n" file (exn-message e)))])
      (repl:load-theory file)))

  ;; REPL loop
  (let loop ()
    (display "hence> ")
    (flush-output)
    (define input (read-line))

    (cond
      [(eof-object? input)
       (displayln "\nGoodbye!")]

      [(or (equal? input "") (regexp-match #rx"^\\s*$" input))
       (loop)]

      [(member input '("quit" "exit" "(quit)" "(exit)"))
       (displayln "Goodbye!")]

      [(member input '("help" "(help)"))
       (display-repl-help)
       (loop)]

      [else
       ;; Try to evaluate as s-expression
       (with-handlers ([exn:fail?
                        (λ (e)
                          (printf "Error: ~a\n" (exn-message e)))])
         (define expr (read (open-input-string input)))
         (cond
           ;; SPL statement - add to interactive theory
           [(spl-statement? expr)
            (repl-theory-buffer (cons expr (repl-theory-buffer)))
            (when (rebuild-interactive-theory)
              (printf "Added: ~a\n" (car expr)))]
           ;; Regular REPL command
           [else
            (define result (eval-repl-expr expr))
            (when (and result (not (void? result)))
              (displayln result))]))
       (loop)])))

(define (display-repl-help)
  (display #<<HELP

=== Hence REPL Commands ===

SPL Statements (build theories interactively):
  (given fact)                 Assert a fact
  (given (pred arg1 arg2))     Assert a predicate fact
  (normally label body head)   Add defeasible rule
  (always label body head)     Add strict rule
  (except label body head)     Add defeater rule
  (prefer label1 label2)       Add superiority (label1 > label2)

Theory Management:
  (load-theory "file.spl")     Load a theory from file
  (show-theory)                Show current interactive theory
  (clear-theory)               Clear interactive theory buffer
  (theories)                   List loaded theories
  (current-theory)             Show current theory
  (set-current-theory! "name") Switch to a different theory
  (reload-theory)              Reload current theory from disk
  (unload-theory)              Unload current theory
  (clear-theories!)            Clear all loaded theories

Queries:
  (query 'literal)             Check if literal is provable
  (explain 'literal)           Explain why literal holds
  (why-not 'literal)           Explain why literal doesn't hold
  (requires 'literal)          What facts would derive literal?
  (status)                     Show all conclusions
  (what-if '((given fact)) 'q) Hypothetical reasoning

Shortcuts:
  (? 'literal)                 Same as (query 'literal)
  (! 'literal)                 Same as (explain 'literal)

Other:
  (help)                       Show this help
  (quit) or (exit)             Exit the REPL

Examples - Interactive theory building:
  hence> (given bird)
  hence> (given penguin)
  hence> (normally r1 bird flies)
  hence> (normally r2 penguin (not flies))
  hence> (prefer r2 r1)
  hence> (status)
  hence> (? 'flies)

Examples - Load and query:
  hence> (load-theory "project.spl")
  hence> (query 'ready_deploy)
  hence> (explain 'ready_deploy)

HELP
))

;; Helper to evaluate quoted expressions and literals
(define (eval-lit lit-expr)
  "Convert a quoted literal expression to a symbol or string for the REPL"
  (match lit-expr
    [(list 'quote sym) sym]  ; 'foo -> foo
    [x x]))                  ; pass through strings, etc.

(define (eval-repl-expr expr)
  "Evaluate a REPL expression"
  (match expr
    ;; Theory management
    [(list 'load-theory path) (repl:load-theory path)]
    [(list 'load path) (repl:load-theory path)]
    [(list 'theories) (repl:theories)]
    [(list 'current-theory) (repl:current-theory)]
    [(list 'set-current-theory! name) (repl:set-current-theory! name)]
    [(list 'reload-theory) (repl:reload-theory)]
    [(list 'reload) (repl:reload-theory)]
    [(list 'unload-theory) (repl:unload-theory)]
    [(list 'unload-theory name) (repl:unload-theory name)]
    [(list 'clear-theories!) (repl:clear-theories!)]

    ;; Interactive theory management
    [(list 'show-theory)
     (define stmts (reverse (repl-theory-buffer)))
     (if (null? stmts)
         (displayln "Interactive theory is empty.")
         (begin
           (displayln "Interactive theory:")
           (for ([s stmts]) (printf "  ~a\n" s))))
     (void)]
    [(list 'clear-theory)
     (repl-theory-buffer '())
     (displayln "Interactive theory cleared.")
     (void)]

    ;; Queries - evaluate quoted literals
    [(list 'query lit) (display-query-result (repl:repl-query (eval-lit lit) #:full? #t))]
    [(list 'query lit '#:type type) (display-query-result (repl:repl-query (eval-lit lit) #:type type #:full? #t))]
    [(list '? lit) (display-query-result (repl:repl-query (eval-lit lit) #:full? #t))]
    [(list 'explain lit) (repl:print-explain (eval-lit lit))]
    [(list '! lit) (repl:print-explain (eval-lit lit))]
    [(list 'why-not lit) (repl:print-why-not (eval-lit lit))]
    [(list 'requires lit) (repl:print-requires (eval-lit lit))]
    [(list 'status) (repl:print-status)]
    [(list 'validate) (display-validation-result (repl:repl-validate))]
    [(list 'what-if claims lit) (display-what-if-result (repl:repl-what-if (eval-lit claims) (eval-lit lit)))]
    [(list 'what-if claims) (display-what-if-result (repl:repl-what-if (eval-lit claims)))]

    ;; Meta
    [(list 'help) (display-repl-help)]
    [(list 'quit) 'quit]
    [(list 'exit) 'quit]

    [_ (printf "Unknown command: ~a\nType (help) for available commands.\n" expr)
       (void)]))

(define (display-query-result qr)
  "Display a query-result struct nicely"
  (define status (repl:query-result-status qr))
  (define lit (repl:query-result-literal qr))
  (define lit-str (literal->string lit))
  (case status
    [(provable) (printf "✓ ~a is provable\n" lit-str)]
    [(refuted) (printf "✗ ~a is refuted\n" lit-str)]
    [(unknown) (printf "? ~a is unknown\n" lit-str)]
    [else (printf "~a: ~a\n" lit-str status)])
  (void))

(define (display-validation-result vr)
  "Display a validation-result struct nicely"
  (define valid? (repl:validation-result-valid? vr))
  (define errors (repl:validation-result-errors vr))
  (define warnings (repl:validation-result-warnings vr))
  (if valid?
      (displayln "✓ Theory is valid")
      (displayln "✗ Theory has issues"))
  (unless (null? errors)
    (displayln "Errors:")
    (for ([e errors]) (printf "  - ~a\n" e)))
  (unless (null? warnings)
    (displayln "Warnings:")
    (for ([w warnings]) (printf "  - ~a\n" w)))
  (void))

(define (display-what-if-result wir)
  "Display a what-if-result struct nicely"
  (define claims (repl:what-if-result-claims wir))
  (define result (repl:what-if-result-result wir))
  (define side-effects (repl:what-if-result-side-effects wir))
  (printf "Hypothetical claims: ~a\n"
          (string-join (map (λ (c) (format "~a" c)) claims) ", "))
  (printf "Result: ~a\n" result)
  (unless (null? side-effects)
    (printf "Side effects: ~a\n"
            (string-join (map literal->string side-effects) ", ")))
  (void))

(define (main args)
  (match args
    [(list) (show-help)]
    [(list "help") (show-help)]
    [(list "--help") (show-help)]
    [(list "-h") (show-help)]
    [(list "version") (show-version)]
    [(list "--version") (show-version)]
    [(list "-v") (show-version)]
    ;; Per-command --help: show usage for specific commands
    [(list cmd "--help") (show-command-help cmd)]
    [(list cmd "-h") (show-command-help cmd)]
    [(list "repl") (cmd-repl)]
    [(list "repl" file) (cmd-repl file)]
    ;; Hence.run commands (REQ-004)
    [(list "new") (cmd-new)]
    [(list "new" file) (cmd-new file)]
    [(list "cp" src) (cmd-cp src)]
    [(list "cp" src dst) (cmd-cp src dst)]
    [(list "ls") (cmd-ls)]
    [(list "ls" "-v") (cmd-ls #:verbose #t)]
    [(list "ls" "--verbose") (cmd-ls #:verbose #t)]
    [(list "rm" url) (cmd-rm url)]
    [(list "next" file "--agent" agent) (cmd-next-agent file agent)]
    [(list "next" file "--agent" agent "--json") (cmd-next-agent-json file agent)]
    [(list "assign" file "--agent" agent) (cmd-assign-agent file agent)]
    [(list "assign" file "--agent" agent "--json") (cmd-assign-agent-json file agent)]
    [(list "board" file "--tree") (cmd-board-tree file)]
    [(list "board" file "-t") (cmd-board-tree file)]
    [(list "board" file "--dag") (cmd-board-dag file)]
    [(list "board" file "-d") (cmd-board-dag file)]
    [(list "board" file "--verbose") (cmd-board-verbose file)]
    [(list "board" file "-v") (cmd-board-verbose file)]
    [(list "board" file "--agent" agent) (cmd-board-agent file agent)]
    [(list "board" file "--agent" agent "--json") (cmd-board-agent-json file agent)]
    [(list "board" file "--json") (cmd-board-json file)]
    [(list "board" file) (cmd-board file)]
    [(list "next" file "--json") (cmd-next-json file)]
    [(list "status" file "--json") (cmd-status-json file)]
    [(list "status" file "--trust") (cmd-status-trust file)]
    [(list "status" file "--trust" "--json") (cmd-status-trust file #:format 'json)]
    [(list "status" file "--trust" "--policy" policy-file) (cmd-status-trust file #:policy-file policy-file)]
    [(list "status" file "--trust" "--policy" policy-file "--json") (cmd-status-trust file #:policy-file policy-file #:format 'json)]
    [(list "status" file "--at" time) (cmd-status-temporal file time)]
    [(list "status" file "--at" time "--json") (cmd-status-temporal file time #:format 'json)]
    [(list "assign" file "--json") (cmd-assign-json file)]
    [(list "next" file) (if hence-agent-default
                            (cmd-next-agent file hence-agent-default)
                            (cmd-next file))]
    [(list "status" file) (cmd-status file)]
    [(list "assign" file) (if hence-agent-default
                              (cmd-assign-agent file hence-agent-default)
                              (cmd-assign file))]
    [(list "complete" file task "--agent" agent) (cmd-complete file task agent)]
    [(list "complete" file task) #:when hence-agent-default (cmd-complete file task hence-agent-default)]
    [(list "claim" file task "--agent" agent) (cmd-claim file task agent)]
    [(list "claim" file task) (cmd-claim file task (or hence-agent-default "system"))]
    [(list "unclaim" file task "--agent" agent) (cmd-unclaim file task agent)]
    [(list "unclaim" file task) (cmd-unclaim file task (or hence-agent-default "system"))]
    [(list "block" file task reason "--agent" agent) (cmd-block file task reason agent)]
    [(list "block" file task reason) #:when hence-agent-default (cmd-block file task reason hence-agent-default)]
    [(list "unblock" file task "--agent" agent) (cmd-unblock file task agent)]
    [(list "unblock" file task) #:when hence-agent-default (cmd-unblock file task hence-agent-default)]
    [(list "assert" file spl "--agent" agent "--task" task) (cmd-assert file spl agent #:task task)]
    [(list "assert" file spl "--task" task "--agent" agent) (cmd-assert file spl agent #:task task)]
    [(list "assert" file spl "--agent" agent) (cmd-assert file spl agent)]
    [(list "assert" file spl "--agent" agent "--json") (cmd-assert-json file spl agent)]
    [(list "assert" file spl "--json" "--agent" agent) (cmd-assert-json file spl agent)]
    [(list "assert" file spl) #:when hence-agent-default (cmd-assert file spl hence-agent-default)]
    [(list "explain" file literal "--json") (cmd-explain file literal #:format 'json)]
    [(list "explain" file literal) (cmd-explain file literal)]
    [(list "why-not" file literal "--json") (cmd-why-not file literal #:format 'json)]
    [(list "why-not" file literal) (cmd-why-not file literal)]
    ;; describe command
    ;; describe command - accepts multiple labels
    [(list* "describe" file labels)
     #:when (and (not (null? labels)) (not (string-prefix? (first labels) "-")))
     ;; Parse labels and optional --json flag
     (define-values (label-list fmt)
       (let loop ([remaining labels] [acc '()] [format 'human])
         (cond
           [(null? remaining) (values (reverse acc) format)]
           [(equal? (first remaining) "--json")
            (loop (rest remaining) acc 'json)]
           [(string-prefix? (first remaining) "-")
            (values (reverse acc) format)]
           [else
            (loop (rest remaining) (cons (first remaining) acc) format)])))
     (if (null? label-list)
         (begin (displayln "Error: No labels specified.\nUsage: hence describe <file> <labels...> [--json]")
                (exit 1))
         (cmd-describe file label-list #:format fmt))]
    ;; require command with optional flags
    ;; JSON output variants (must come before generic --assume patterns)
    [(list "require" file literal "--format" "json")
     (cmd-require-json file literal)]
    [(list "require" file literal "--format" "json" "--assume" assumes ...)
     (cmd-require-json file literal #:assume (parse-assume-args assumes))]
    ;; Verbose flags
    [(list "require" file literal "-v") (cmd-require file literal #:verbose #t)]
    [(list "require" file literal "--verbose") (cmd-require file literal #:verbose #t)]
    [(list "require" file literal "-v" "--assume" assumes ...)
     (cmd-require file literal #:verbose #t #:assume (parse-assume-args assumes))]
    [(list "require" file literal "--verbose" "--assume" assumes ...)
     (cmd-require file literal #:verbose #t #:assume (parse-assume-args assumes))]
    ;; Generic assume (must come last as it's greedy)
    [(list "require" file literal "--assume" assumes ...)
     (let ([args (parse-assume-args assumes)])
       ;; Check for --format json at end
       (if (and (>= (length args) 2)
                (equal? (list-ref args (- (length args) 2)) "--format")
                (equal? (last args) "json"))
           (cmd-require-json file literal #:assume (take args (- (length args) 2)))
           ;; Check for -v or --verbose at end
           (if (or (equal? (last args) "-v") (equal? (last args) "--verbose"))
               (cmd-require file literal #:verbose #t #:assume (drop-right args 1))
               (cmd-require file literal #:assume args))))]
    [(list "require" file literal) (cmd-require file literal)]
    ;; What-if command - hypothetical reasoning
    [(list* "what-if" file facts)
     #:when (and (not (null? facts)) (not (string-prefix? (first facts) "-")))
     ;; Parse facts and optional --json flag
     (define-values (fact-list fmt)
       (let loop ([remaining facts] [acc '()] [format 'human])
         (cond
           [(null? remaining) (values (reverse acc) format)]
           [(equal? (first remaining) "--json")
            (loop (rest remaining) acc 'json)]
           [(string-prefix? (first remaining) "-")
            (values (reverse acc) format)]
           [else
            (loop (rest remaining) (cons (first remaining) acc) format)])))
     (if (null? fact-list)
         (begin (displayln "Error: No facts specified.\nUsage: hence what-if <file> <facts...> [--json]")
                (exit 1))
         (cmd-what-if file fact-list #:format fmt))]
    [(list "what-if") (displayln "Error: Missing arguments.\nUsage: hence what-if <file> <facts...> [--json]") (exit 1)]
    [(list "what-if" _) (displayln "Error: Missing facts.\nUsage: hence what-if <file> <facts...> [--json]") (exit 1)]
    [(list "trace" file) (cmd-trace file)]
    [(list "validate" file "--strict" "--json") (cmd-validate file #:format 'json #:strict #t)]
    [(list "validate" file "--strict") (cmd-validate file #:strict #t)]
    [(list "validate" file "--json") (cmd-validate file #:format 'json)]
    [(list "validate" file) (cmd-validate file)]
    [(list "llm") (cmd-llm)]
    [(list "llm" "dfl") (cmd-llm "dfl")]
    [(list "llm" "spl") (cmd-llm "spl")]
    ;; Identity commands
    [(list "whoami") (cmd-whoami)]
    [(list "whoami" "--json") (cmd-whoami #:format 'json)]
    [(list "info" file "--json") (cmd-info file #:format 'json)]
    [(list "info" file) (cmd-info file)]
    ;; Skill commands
    [(list "init" file) (cmd-init file)]
    [(list "skill" "init") (cmd-skill-init)]
    ;; Process mining commands
    [(list "extract-log" file "--format" fmt) (cmd-extract-log (list file) #:format fmt)]
    [(list "extract-log" file) (cmd-extract-log (list file))]
    [(list* "extract-log" files)
     #:when (and (not (null? files))
                 (not (string-prefix? (first files) "-")))
     ;; Parse files and optional --format flag
     (define-values (file-list fmt)
       (let loop ([remaining files] [acc '()] [format "json"])
         (cond
           [(null? remaining) (values (reverse acc) format)]
           [(equal? (first remaining) "--format")
            (if (null? (rest remaining))
                (values (reverse acc) format)
                (loop (cddr remaining) acc (second remaining)))]
           [(string-prefix? (first remaining) "-")
            (values (reverse acc) format)]
           [else
            (loop (rest remaining) (cons (first remaining) acc) format)])))
     (if (null? file-list)
         (begin (displayln "Error: No files specified.\nUsage: hence extract-log <files...> [--format json|summary]")
                (exit 1))
         (cmd-extract-log file-list #:format fmt))]
    [(list "learn" file "--format" fmt) (cmd-learn (list file) #:format fmt)]
    [(list "learn" file) (cmd-learn (list file))]
    [(list* "learn" files)
     #:when (and (not (null? files))
                 (not (string-prefix? (first files) "-")))
     ;; Parse files and optional flags
     (define-values (file-list fmt min-sup min-conf)
       (let loop ([remaining files] [acc '()] [format "dfl"] [sup 1] [conf 0.5])
         (cond
           [(null? remaining) (values (reverse acc) format sup conf)]
           [(equal? (first remaining) "--format")
            (if (null? (rest remaining))
                (loop '() acc format sup conf)
                (loop (cddr remaining) acc (second remaining) sup conf))]
           [(equal? (first remaining) "--min-support")
            (if (null? (rest remaining))
                (loop '() acc format sup conf)
                (loop (cddr remaining) acc format (string->number (second remaining)) conf))]
           [(equal? (first remaining) "--min-confidence")
            (if (null? (rest remaining))
                (loop '() acc format sup conf)
                (loop (cddr remaining) acc format sup (string->number (second remaining))))]
           [(string-prefix? (first remaining) "-")
            (values (reverse acc) format sup conf)]
           [else
            (loop (rest remaining) (cons (first remaining) acc) format sup conf)])))
     (if (null? file-list)
         (begin (displayln "Error: No files specified.\nUsage: hence learn <files...> [--format dfl|json|summary]")
                (exit 1))
         (cmd-learn file-list #:format fmt #:min-support min-sup #:min-confidence min-conf))]
    ;; validate-rules command
    [(list* "validate-rules" args)
     #:when (not (null? args))
     ;; Parse: validate-rules <traces...> --against <existing-file> [--format fmt]
     (define-values (trace-files existing-file fmt)
       (let loop ([remaining args] [traces '()] [existing #f] [format "summary"])
         (cond
           [(null? remaining) (values (reverse traces) existing format)]
           [(equal? (first remaining) "--against")
            (if (null? (rest remaining))
                (values (reverse traces) existing format)
                (loop (cddr remaining) traces (second remaining) format))]
           [(equal? (first remaining) "--format")
            (if (null? (rest remaining))
                (values (reverse traces) existing format)
                (loop (cddr remaining) traces existing (second remaining)))]
           [(string-prefix? (first remaining) "-")
            (values (reverse traces) existing format)]
           [else
            (loop (rest remaining) (cons (first remaining) traces) existing format)])))
     (cond
       [(null? trace-files)
        (displayln "Error: No trace files specified.\nUsage: hence validate-rules <traces...> --against <file>")
        (exit 1)]
       [(not existing-file)
        (displayln "Error: Missing --against <file>.\nUsage: hence validate-rules <traces...> --against <file>")
        (exit 1)]
       [else
        (cmd-validate-rules trace-files existing-file #:format fmt)])]
    ;; Missing argument errors
    [(list "next") (displayln "Error: Missing file argument.\nUsage: hence next <file>") (exit 1)]
    [(list "status") (displayln "Error: Missing file argument.\nUsage: hence status <file>") (exit 1)]
    [(list "assign") (displayln "Error: Missing file argument.\nUsage: hence assign <file>") (exit 1)]
    [(list "board") (displayln "Error: Missing file argument.\nUsage: hence board <file>") (exit 1)]
    [(list "trace") (displayln "Error: Missing file argument.\nUsage: hence trace <file>") (exit 1)]
    [(list "validate") (displayln "Error: Missing file argument.\nUsage: hence validate <file>") (exit 1)]
    [(list "extract-log") (displayln "Error: Missing file argument.\nUsage: hence extract-log <files...> [--format json|summary]") (exit 1)]
    [(list "learn") (displayln "Error: Missing file argument.\nUsage: hence learn <files...> [--format dfl|json|summary]") (exit 1)]
    [(list "validate-rules") (displayln "Error: Missing arguments.\nUsage: hence validate-rules <traces...> --against <file>") (exit 1)]
    [(list "complete") (displayln "Error: Missing arguments.\nUsage: hence complete <file> <task> --agent <name>") (exit 1)]
    [(list "complete" _) (displayln "Error: Missing task argument.\nUsage: hence complete <file> <task> --agent <name>") (exit 1)]
    [(list "complete" file task) (cmd-complete file task "system")]
    [(list "claim") (displayln "Error: Missing arguments.\nUsage: hence claim <file> <task>") (exit 1)]
    [(list "claim" _) (displayln "Error: Missing task argument.\nUsage: hence claim <file> <task>") (exit 1)]
    [(list "unclaim") (displayln "Error: Missing arguments.\nUsage: hence unclaim <file> <task>") (exit 1)]
    [(list "unclaim" _) (displayln "Error: Missing task argument.\nUsage: hence unclaim <file> <task>") (exit 1)]
    [(list "block") (displayln "Error: Missing arguments.\nUsage: hence block <file> <task> <reason> --agent <name>") (exit 1)]
    [(list "block" _) (displayln "Error: Missing task and reason.\nUsage: hence block <file> <task> <reason> --agent <name>") (exit 1)]
    [(list "block" _ _) (displayln "Error: Missing reason argument.\nUsage: hence block <file> <task> <reason> --agent <name>") (exit 1)]
    [(list "block" _ _ _) (displayln "Error: Missing --agent flag.\nUsage: hence block <file> <task> <reason> --agent <name>") (exit 1)]
    [(list "unblock") (displayln "Error: Missing arguments.\nUsage: hence unblock <file> <task> --agent <name>") (exit 1)]
    [(list "unblock" _) (displayln "Error: Missing task argument.\nUsage: hence unblock <file> <task> --agent <name>") (exit 1)]
    [(list "unblock" _ _) (displayln "Error: Missing --agent flag.\nUsage: hence unblock <file> <task> --agent <name>") (exit 1)]
    [(list "assert") (displayln "Error: Missing arguments.\nUsage: hence assert <file> <spl> --agent <name>") (exit 1)]
    [(list "assert" _) (begin
                         (displayln "Error: Missing SPL content.\nUsage: hence assert <file> <spl> --agent <name>")
                         (displayln "\nExamples:")
                         (displayln "  hence assert plan.spl '(given discovered-issue)' --agent coder")
                         (displayln "  hence assert plan.spl '(normally r1 found-bug needs-fix)' --agent coder")
                         (displayln "  hence assert plan.spl '(except d1 security-risk (not ready-deploy))' --agent security")
                         (exit 1))]
    [(list "assert" _ _) (displayln "Error: Missing --agent flag.\nUsage: hence assert <file> <spl> --agent <name>") (exit 1)]
    [(list "explain") (displayln "Error: Missing arguments.\nUsage: hence explain <file> <literal>") (exit 1)]
    [(list "explain" _) (displayln "Error: Missing literal argument.\nUsage: hence explain <file> <literal>") (exit 1)]
    [(list "why-not") (displayln "Error: Missing arguments.\nUsage: hence why-not <file> <literal>") (exit 1)]
    [(list "why-not" _) (displayln "Error: Missing literal argument.\nUsage: hence why-not <file> <literal>") (exit 1)]
    [(list "describe") (displayln "Error: Missing arguments.\nUsage: hence describe <file> <labels...> [--json]") (exit 1)]
    [(list "describe" _) (displayln "Error: Missing label argument.\nUsage: hence describe <file> <labels...> [--json]") (exit 1)]
    [(list "require") (displayln "Error: Missing arguments.\nUsage: hence require <file> <literal> [-v] [--assume <facts>]") (exit 1)]
    [(list "require" _) (displayln "Error: Missing literal argument.\nUsage: hence require <file> <literal> [-v] [--assume <facts>]") (exit 1)]
    [(list cmd file arg rest ...)
     #:when (and (string? arg) (string-prefix? arg "-"))
     (printf "Error: Unknown flag '~a' for command '~a'.~n" arg cmd)
     (displayln "Note: Flags must come after the file argument.")
     (displayln "Use 'hence help' for usage.")
     (exit 1)]
    [(list cmd rest ...)
     #:when (and (string? cmd) (string-prefix? cmd "-"))
     (printf "Error: Unknown flag '~a'. Flags are command-specific.~n" cmd)
     (displayln "Use 'hence help' for usage.")
     (exit 1)]
    [_ (displayln "Unknown command. Use 'hence help' for usage.")
       (exit 1)]))

(module+ main
  (main (vector->list (current-command-line-arguments))))
