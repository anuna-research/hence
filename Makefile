# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

PREFIX ?= /usr/local

.PHONY: all build distribute test install install-dist uninstall clean help

all: build

# Build executable (requires Racket at runtime)
# Use this for development when you have Racket installed
build:
	raco exe -o hence main.rkt

# Build standalone distribution (no Racket required at runtime)
# Creates hence-dist/ with binary and bundled runtime
distribute:
	raco exe -o hence main.rkt
	rm -rf hence-dist
	raco distribute hence-dist hence

# Run tests
test:
	raco test tests/

# Install development build (requires Racket at runtime)
install: build
	install -d $(PREFIX)/bin
	install -m 755 hence $(PREFIX)/bin/hence

# Install standalone distribution (no Racket required)
install-dist: distribute
	install -d $(PREFIX)/bin
	install -d $(PREFIX)/lib
	cp -r hence-dist/lib/plt $(PREFIX)/lib/
	install -m 755 hence-dist/bin/hence $(PREFIX)/bin/hence

# Remove from PATH
uninstall:
	rm -f $(PREFIX)/bin/hence
	rm -rf $(PREFIX)/lib/plt/hence

# Clean build artifacts
clean:
	rm -f hence
	rm -rf hence-dist/
	rm -rf compiled/
	rm -rf tests/compiled/
	find . -name "compiled" -type d -exec rm -rf {} + 2>/dev/null || true

# Show help
help:
	@echo "hence - Multi-agent LLM plan coordination CLI"
	@echo ""
	@echo "Targets:"
	@echo "  make build        - Build executable (requires Racket at runtime)"
	@echo "  make distribute   - Build standalone distribution (no Racket needed)"
	@echo "  make test         - Run test suite"
	@echo "  make install      - Install dev build to $(PREFIX)/bin (needs Racket)"
	@echo "  make install-dist - Install standalone to $(PREFIX) (no Racket needed)"
	@echo "  make uninstall    - Remove from $(PREFIX)"
	@echo "  make clean        - Remove build artifacts"
	@echo ""
	@echo "Options:"
	@echo "  PREFIX=<path>     - Install prefix (default: /usr/local)"
	@echo ""
	@echo "Examples:"
	@echo "  make install                    # Dev install to /usr/local/bin"
	@echo "  make install-dist               # Standalone install to /usr/local"
	@echo "  make install-dist PREFIX=~/.local  # Standalone install to ~/.local"
	@echo ""
	@echo "Note: 'make build' creates a thin executable that requires Racket."
	@echo "      'make distribute' bundles the Racket runtime for portability."
