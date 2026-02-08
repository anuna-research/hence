; SPDX-License-Identifier: AGPL-3.0-or-later
; Copyright (c) 2026 Anuna Research

#lang info

(define collection "hence")
(define deps '("base" "spindle" "crypto"))
(define build-deps '("rackunit-lib"))
(define pkg-desc "CLI for multi-agent LLM coordination using defeasible logic")
(define version "0.4.1")
(define pkg-authors '("anuna"))
(define license 'AGPL-3.0)

;; Create a launcher for the CLI
(define racket-launcher-names '("hence"))
(define racket-launcher-libraries '("main.rkt"))
