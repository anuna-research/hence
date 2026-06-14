# Contributing to hence

hence is a Rust CLI for multi-agent LLM plan coordination, built on the
[spindle](https://codeberg.org/anuna/spindle-rust) defeasible-logic reasoning
engine. This guide gets you from a fresh clone to a passing test suite.

## Prerequisites

- **Rust 1.85+** (edition 2024) — install via [rustup](https://rustup.rs/)
- **spindle-rust as a sibling directory** — `Cargo.toml` uses path
  dependencies (`../spindle-rust/crates/spindle-core` and `spindle-parser`),
  so hence will not build without it:

```bash
# Clone both repos side by side — the layout matters
git clone https://codeberg.org/anuna/spindle-rust.git
git clone https://codeberg.org/anuna/hence.git
cd hence
```

If you cloned hence first and `cargo build` fails with
`failed to load source for dependency spindle-core`, clone spindle-rust into
the parent directory and retry.

## Build, test, lint

```bash
make build      # release binary at target/release/hence
make test       # fast test suite (no network)
make test-p2p   # P2P network tests (mDNS sync, ~5 min, marked #[ignore])
make check      # fast tests + rustfmt + clippy (what CI runs)
make install    # install to ~/.local/bin (override with PREFIX=...)
```

CI (Woodpecker, `.woodpecker/`) runs `cargo test`, `cargo fmt --check`, and
`cargo clippy -- -D warnings` on Linux. Please run `make check` before
submitting.

## Code conventions

- Errors go through `CliError` (`src/error.rs`) with semantic exit codes:
  2 = parse, 3 = validation, 4 = network, 5 = permission. Don't `unwrap()` in
  production paths — propagate with `?` and a contextual message.
- Plan-file mutations must hold `PlanFileLock` (`src/filelock.rs`) so
  concurrent agents can't corrupt or lose updates.
- Human-facing output goes to stderr; machine-readable output (`--json`) goes
  to stdout. Respect `--quiet` and `--no-color`.
- Requirement IDs (`REQ-*`, `CON-*`) in comments refer to specs under
  `specs/`.

## Project layout

- `src/main.rs` — clap CLI definition and dispatch
- `src/commands/` — one module per subcommand
- `src/plan.rs`, `src/task.rs`, `src/lifecycle.rs` — plan loading, reasoning,
  task lifecycle (claim/complete/block)
- `src/p2p.rs`, `src/swarm.rs`, `src/sync.rs`, `src/storage.rs` — libp2p
  sync, encrypted replica storage
- `src/providers/`, `src/container/`, `src/context/` — agent spawning (PTY +
  git worktree), prompt assembly, result evaluation
- `tests/` — integration tests (`cargo test`); LLM providers are faked with
  shell-script stubs, no real LLM calls

## Releases

Maintainers run `./release.sh`, which bumps `Cargo.toml`, runs tests + lints,
tags, and pushes; Woodpecker builds and uploads platform binaries to
`https://files.anuna.io/hence/`.
