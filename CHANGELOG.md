# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Agent supervision system with leases, liveness monitoring, and failure propagation (IMPL-006)
  - Supervisor and evaluator claim categories with Ed25519 identity
  - Lease-based task claims with `(during ...)` temporal bounds and activity-gated renewal
  - Passive agent liveness monitoring via PTY output and worktree mtime observation
  - Event-driven supervisor loop with configurable `--idle-timeout` and `--timeout` flags
  - Stale and timeout assertions that defeat active claims
  - Retry preferences so re-claims defeat prior stale/timeout rules
  - Failure propagation rules across dependency graph edges (including transitive)
  - Per-task retry policy with permanent failure on exhaustion
  - Delegation records recorded atomically with task claims
  - Supervision state integrated into `status` and `board` displays
  - Temporal filtering in the reasoning pipeline
- `CONTRIBUTING.md` documenting the sibling `spindle-rust` checkout required
  to build from source
- Unit tests for `identity.rs` (key generation, PKCS#8 round-trip, file
  permissions)
- Release-mode perf job in CI so NFR-007 bounds (binary size, latency) are
  actually enforced
- Static documentation site deployed via Cloudflare Pages
- Plugins & Extensibility documentation page (SPEC-008)
- SPEC-011 ask primitive specification for human-in-the-loop fact elicitation

### Security

- Identity files (`identity.json`, `evaluator-identity.json`) are now written
  with mode 0o600; loading repairs group/world-readable identities in place
- Bootstrap peer hints are validated as multiaddrs before being cached, so a
  malicious peer can't poison the reconnection registry
- Capability tokens are validated before URL-path interpolation in the
  hence.run client
- `replica_path` rejects non-hex plan ids, closing a path-traversal footgun

### Fixed

- P2P plan appends now hold an advisory lock across the
  decrypt-append-reencrypt cycle, fixing lost updates when concurrent agents
  mutate the same plan
- Local plan appends via lifecycle commands now lock the plan file and fsync,
  matching the spawn path's durability guarantees
- Replica writes are atomic (temp file + rename), so a crash mid-write can no
  longer corrupt a replica
- `task complete` uses the format-aware separator in the emitted
  `completed-*` literal instead of hardcoding the SPL hyphen
- Deduplicate propagation rules and increase idle timeout to 20 minutes
- O(T*C) to O(C) supervision info extraction for large plans
- Sync dummy CLI scripts before exec to avoid ETXTBSY on Linux
- CSS specificity for pre and callout padding over Tailwind reset
- Plugins page sidebar structure

## [0.6.7] - 2026-02-19

### Added

- Plugin extensibility system (SPEC-008) with 52 tests covering CON-001 through CON-006
- Post-plan-complete lifecycle hook for plugins

### Fixed

- Avoid racy `set_var` in plugin discovery tests

## [0.6.6] - 2026-02-18

### Fixed

- Use in-memory tree merge to prevent plan file overwrite during merge operations

## [0.6.5] - 2026-02-18

### Added

- `watch` command exits successfully when all tasks are complete
- Agent memory scoped by repository to prevent cross-repo leakage
- Task completion recording in `watch --spawn` mode

### Fixed

- Detect unborn HEAD instead of `is_empty` for empty repositories
- Handle empty repos with no initial commit in spawn

## [0.6.4] - 2026-02-18

### Fixed

- Ensure agent work is committed and merged in spawn
- Resolve agent nesting, worktree reuse, and evaluation issues

## [0.6.3] - 2026-02-18

### Fixed

- Drop `openssl-sys` dependency by disabling `git2` default features

## [0.6.2] - 2026-02-18

### Added

- Spawn subsystem implementation (IMPL-005) with `spawn` and `watch` commands
- Per-provider emdash alignment tests

### Fixed

- SPEC-007 bugs: schemeless URLs, strict false positives, init metadata
- SPEC-006 bugs and UX issues for LLM agent workflows
- Align provider registry with emdash source of truth

## [0.6.1] - 2026-02-17

### Changed

- Compact LLM and skill references per SkillsBench findings

## [0.6.0] - 2026-02-17

### Added

- CLI guidelines audit (IMPL-010) implementing [clig.dev](https://clig.dev) best practices:
  - XDG Base Directory Specification compliance for all paths
  - `HENCE_PLAN` env var and `--file`/`-f` global flag for plan selection
  - Diagnostic and error output routed through stderr
  - `HENCE_DEBUG=1` structured logging with OTel-compatible spans
  - Passphrase read from stdin instead of CLI arguments
  - Semantic exit codes (2=parse, 3=validation, 4=network, 5=permission)
  - TTY detection gating human-friendly formatting
  - ANSI color for task states, errors, warnings, and proof trees
  - SIGINT/SIGTERM handler with graceful worktree cleanup
  - Progress spinners for spawn, sync, and translate operations
  - Subcommand namespaces: `plan`, `task`, `agent`, `remote`, `query`, `learn`
  - `--dry-run` flag for `remote rm` and `remote forget`
  - `--no-color` global flag with `NO_COLOR` env and TTY detection
  - `-q`/`--quiet` global flag to suppress non-essential stderr diagnostics
  - TTY passphrase prompt for `hence forget`
  - `long_about` help text with hence.run documentation links
  - Curated help on bare invocation instead of raw clap usage dump
- `hence serve` persistent P2P sync daemon
- Thence features (IMPL-009): events, sessions, headless invocation, review, translate
  - NDJSON event sink with event catalogue
  - Worktree provisioning config with file materialization (symlink/copy)
  - Headless agent invocation module for non-interactive CLI spawning
  - NDJSON event streaming through spawn and watch lifecycle
  - SQLite-backed session store for plan execution tracking
  - `review` command for headless plan review via agent
  - `session` and `sessions` commands with session store
  - `--dry-run` flag for `spawn` and `watch` commands
  - Claim defeat after dry-run to restore task to ready state
  - SPL syntax reference prompt for LLM translation
  - `translate` command for markdown-to-SPL conversion with error recovery
  - Ambiguity detection checklist embedded in review prompt
- Peer-to-peer plan coordination (REQ-007)
  - Set-union sync protocol with form identity (SHA-256) and bloom filter
  - Plan locator parser with `hence://` URI scheme and BIP-39 passphrase detection
  - Local replica storage with encrypted file format
  - `cp --p2p`, unified `ls`, and `forget` commands
  - libp2p swarm with gossipsub, mDNS discovery
  - SPAKE2 authentication and Argon2id discovery ID derivation
  - Encrypted sync traffic and authenticated gossipsub broadcasts
  - Offline operations and reconnection
  - Unified libp2p PeerId with Ed25519 agent identity
  - Kademlia DHT WAN discovery and relay NAT traversal
  - Per-command P2P sync lifecycle

### Changed

- Compact LLM and skill references per SkillsBench findings

## [0.5.7] - 2026-02-17

### Fixed

- Install `zip` in Windows CI build step

## [0.5.6] - 2026-02-17

### Fixed

- Use correct darwin23.5 toolchain names for macOS 14.5 SDK in CI

## [0.5.5] - 2026-02-17

### Added

- `summary` and `completions` commands

### Fixed

- Replace deprecated `cargo_bin` with `cargo_bin_cmd` macro

## [0.5.3] - 2026-02-16

### Fixed

- Make git clone idempotent for shared Woodpecker workspace

## [0.5.2] - 2026-02-16

_CI and release tooling updates only._

## [0.5.1] - 2026-02-16

### Added

- `hence skill init` command to install Claude Code skill
- `hence whoami` command to show Ed25519 public key
- `hence info` command and plan metadata convention
- `hence init` command to scaffold new plans
- `HENCE_AGENT` env var as default for `--agent` flag
- Plan metadata header in `hence board`
- Strict validation warning on missing `(meta plan ...)`
- `--dag` flag for `board` command
- Cross-platform CI/CD release builds (macOS, Linux, Windows) with Woodpecker + Cloudflare R2
- Install script for Codeberg releases

### Changed

- Complete rewrite from Racket to Rust

## [0.5.0] - 2026-02-16

### Added

- `hence skill init` command to install Claude Code skill
- `hence whoami` command to show Ed25519 public key
- `hence info` command and plan metadata convention
- `hence init` command to scaffold new plans
- `HENCE_AGENT` env var as default for `--agent` flag
- Plan metadata header in `hence board`
- Strict validation warning on missing `(meta plan ...)`

## [0.4.2] - 2026-02-09

### Fixed

- CI YAML parse error from heredoc usage

## [0.4.1] - 2026-02-08

### Added

- Chain cancellation pattern for block/unblock and claim/unclaim cycles
- `hence unclaim` command to release claimed tasks

### Fixed

- 12 UX issues identified in first-time LLM agent review
- Tests updated to match current explain output and abduce behavior
- macOS installer wrapper script for OpenSSL library loading

## [0.3.7] - 2026-01-28

### Fixed

- Install spindle from git in release CI for latest accessors

## [0.3.6] - 2026-01-28

### Fixed

- Install spindle from git in CI for latest `ast-meta-stmt` accessors

## [0.3.5] - 2026-01-28

### Added

- `hence describe` command for inspecting rules, facts, and literals

### Fixed

- Preserve meta statements when uploading plans to hence.run

## [0.3.4] - 2026-01-27

### Fixed

- Install runtime libraries with binary for standalone distribution

## [0.3.3] - 2026-01-26

### Fixed

- Add crypto package to CI pipelines

## [0.3.1] - 2026-01-26

### Added

- hence.run integration for remote plan storage and collaboration (REQ-004)
- `ls -v` to show all capability URLs on plan create
- `--agent` flag support for claim command

### Fixed

- `--dag` rendering rewritten with ascii-dag approach
- `board --tree` now shows nested tasks for SPL plans
- Local and remote plan reasoning equivalence

## [0.2.4] - 2026-01-22

### Fixed

- Board command now works with SPL kebab-case naming

## [0.2.3] - 2026-01-22

### Fixed

- SPL naming convention support in lifecycle commands and JSON serialization

## [0.2.2] - 2026-01-21

### Added

- `(claims ...)` wrapper with metadata for assert, complete, block, and unblock
- `--tree` option for board command to visualize dependencies

### Fixed

- Detect file format for `complete` and `block` output

### Changed

- Default format switched to Spindle Lisp (SPL)

## [0.2.0] - 2026-01-21

### Added

- Interactive REPL with theory building
- First-order variable support and SPL test suite
- `hence llm` command for SPL reference

## [0.1.6] - 2026-01-18

### Added

- Detailed version output with `git describe`

## [0.1.5] - 2026-01-17

### Added

- Abductive planning with defeater analysis (REQ-002)
  - `require` command for abductive reasoning with JSON output
  - Common facts display for multiple paths
  - Defeater analysis, rule provenance, and flags
- Process mining integration (REQ-001)
  - `extract-log` and `learn` commands
  - `validate-rules` command
  - Timestamps for discovery commands
- Enhanced `why-not` with DL(partial) proof condition analysis

### Changed

- Use spindle AST instead of ad-hoc parsing for mining

## [0.1.4] - 2026-01-16

### Added

- `assert` command for recording discoveries with full DSL power
- Blocker/unblocker pattern in LLM reference
- Quick install script

## [0.1.3] - 2026-01-16

### Added

- `board` command for kanban visualization
- `version` subcommand
- `claim`, `unblock` commands with `--json` and `--agent` flags

### Fixed

- Block/unblock made append-only for concurrent safety

## [0.1.2] - 2026-01-15

### Added

- `unblock` command to remove task blocks

## [0.1.1] - 2026-01-15

### Added

- Woodpecker CI/CD for macOS and Linux releases
- `require` command for abductive reasoning
- Semantic annotations in `explain` command
- `@import` support for modular plan composition
- Makefile for build and test
- Test suite for hence CLI

### Fixed

- Filter assignments by completion/superiority, show defeats in explain
- Help examples use correct propositional syntax
- Show helpful error for missing command arguments
- `complete` command validates task exists before adding fact
- `block` command adds defeater rule to prevent ready tasks
- `make install` builds binary and installs to PATH

[Unreleased]: https://codeberg.org/hence/hence/compare/v0.6.7...HEAD
[0.6.7]: https://codeberg.org/hence/hence/compare/v0.6.6...v0.6.7
[0.6.6]: https://codeberg.org/hence/hence/compare/v0.6.5...v0.6.6
[0.6.5]: https://codeberg.org/hence/hence/compare/v0.6.4...v0.6.5
[0.6.4]: https://codeberg.org/hence/hence/compare/v0.6.3...v0.6.4
[0.6.3]: https://codeberg.org/hence/hence/compare/v0.6.2...v0.6.3
[0.6.2]: https://codeberg.org/hence/hence/compare/v0.6.1...v0.6.2
[0.6.1]: https://codeberg.org/hence/hence/compare/v0.6.0...v0.6.1
[0.6.0]: https://codeberg.org/hence/hence/compare/v0.5.7...v0.6.0
[0.5.7]: https://codeberg.org/hence/hence/compare/v0.5.6...v0.5.7
[0.5.6]: https://codeberg.org/hence/hence/compare/v0.5.5...v0.5.6
[0.5.5]: https://codeberg.org/hence/hence/compare/v0.5.3...v0.5.5
[0.5.3]: https://codeberg.org/hence/hence/compare/v0.5.2...v0.5.3
[0.5.2]: https://codeberg.org/hence/hence/compare/v0.5.1...v0.5.2
[0.5.1]: https://codeberg.org/hence/hence/compare/v0.5.0...v0.5.1
[0.5.0]: https://codeberg.org/hence/hence/compare/v0.4.2...v0.5.0
[0.4.2]: https://codeberg.org/hence/hence/compare/v0.4.1...v0.4.2
[0.4.1]: https://codeberg.org/hence/hence/compare/v0.3.7...v0.4.1
[0.3.7]: https://codeberg.org/hence/hence/compare/v0.3.6...v0.3.7
[0.3.6]: https://codeberg.org/hence/hence/compare/v0.3.5...v0.3.6
[0.3.5]: https://codeberg.org/hence/hence/compare/v0.3.4...v0.3.5
[0.3.4]: https://codeberg.org/hence/hence/compare/v0.3.3...v0.3.4
[0.3.3]: https://codeberg.org/hence/hence/compare/v0.3.1...v0.3.3
[0.3.1]: https://codeberg.org/hence/hence/compare/v0.2.4...v0.3.1
[0.2.4]: https://codeberg.org/hence/hence/compare/v0.2.3...v0.2.4
[0.2.3]: https://codeberg.org/hence/hence/compare/v0.2.2...v0.2.3
[0.2.2]: https://codeberg.org/hence/hence/compare/v0.2.0...v0.2.2
[0.2.0]: https://codeberg.org/hence/hence/compare/v0.1.6...v0.2.0
[0.1.6]: https://codeberg.org/hence/hence/compare/v0.1.5...v0.1.6
[0.1.5]: https://codeberg.org/hence/hence/compare/v0.1.4...v0.1.5
[0.1.4]: https://codeberg.org/hence/hence/compare/v0.1.3...v0.1.4
[0.1.3]: https://codeberg.org/hence/hence/compare/v0.1.2...v0.1.3
[0.1.2]: https://codeberg.org/hence/hence/compare/v0.1.1...v0.1.2
[0.1.1]: https://codeberg.org/hence/hence/releases/tag/v0.1.1
