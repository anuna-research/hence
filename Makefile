# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

PREFIX ?= $(HOME)/.local

.PHONY: all build test check install uninstall clean help

all: build

build:
	cargo build --release

test:
	cargo test

check:
	cargo fmt --check
	cargo clippy -- -D warnings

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
	@echo "  make test      - Run test suite"
	@echo "  make check     - Run fmt + clippy"
	@echo "  make install   - Install to $(PREFIX)/bin"
	@echo "  make uninstall - Remove from $(PREFIX)/bin"
	@echo "  make clean     - Remove build artifacts"
	@echo ""
	@echo "Options:"
	@echo "  PREFIX=<path>  - Install prefix (default: ~/.local)"
