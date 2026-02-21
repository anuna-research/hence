# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

PREFIX ?= $(HOME)/.local

.PHONY: all build test test-p2p check lint clippy fmt fmt-fix install uninstall clean help

all: build

build:
	cargo build --release

test:
	cargo test

test-p2p:
	cargo test -- --ignored

test-all:
	cargo test -- --include-ignored

check: test lint

lint:
	cargo fmt --check
	cargo clippy -- -D warnings

clippy:
	cargo clippy -- -D warnings

fmt:
	cargo fmt --check

fmt-fix:
	cargo fmt

install: build
	install -d $(PREFIX)/bin
	install -m 755 target/release/hence $(PREFIX)/bin/hence

uninstall:
	rm -f $(PREFIX)/bin/hence

clean:
	cargo clean

help:
	@echo "hence - Multi-agent LLM plan coordination CLI"
	@echo ""
	@echo "Targets:"
	@echo "  make build     - Build release binary"
	@echo "  make test      - Run fast test suite (excludes P2P network tests)"
	@echo "  make test-p2p  - Run P2P network tests (mDNS sync, ~5 min)"
	@echo "  make test-all  - Run all tests including P2P"
	@echo "  make check     - Run fast tests and lint"
	@echo "  make lint      - Run fmt check and clippy"
	@echo "  make clippy    - Run clippy lints"
	@echo "  make fmt       - Check formatting"
	@echo "  make fmt-fix   - Auto-fix formatting"
	@echo "  make install   - Install to $(PREFIX)/bin"
	@echo "  make uninstall - Remove from $(PREFIX)/bin"
	@echo "  make clean     - Remove build artifacts"
	@echo ""
	@echo "Options:"
	@echo "  PREFIX=<path>  - Install prefix (default: ~/.local)"
