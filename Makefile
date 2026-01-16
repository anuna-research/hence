# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

PREFIX ?= /usr/local

.PHONY: all build test install uninstall clean help

all: build

# Build standalone executable
build:
	raco exe -o hence main.rkt

# Run tests
test:
	raco test tests/

# Build and install to PATH
install: build
	install -d $(PREFIX)/bin
	install -m 755 hence $(PREFIX)/bin/hence

# Remove from PATH
uninstall:
	rm -f $(PREFIX)/bin/hence

# Clean build artifacts
clean:
	rm -f hence
	rm -rf compiled/
	rm -rf tests/compiled/
	find . -name "compiled" -type d -exec rm -rf {} + 2>/dev/null || true

# Show help
help:
	@echo "hence - Multi-agent LLM plan coordination CLI"
	@echo ""
	@echo "Targets:"
	@echo "  make build     - Build standalone executable"
	@echo "  make test      - Run test suite"
	@echo "  make install   - Build and install to $(PREFIX)/bin"
	@echo "  make uninstall - Remove from $(PREFIX)/bin"
	@echo "  make clean     - Remove build artifacts"
	@echo ""
	@echo "Options:"
	@echo "  PREFIX=<path>  - Install prefix (default: /usr/local)"
	@echo ""
	@echo "Examples:"
	@echo "  make install                # Install to /usr/local/bin"
	@echo "  make install PREFIX=~/.local  # Install to ~/.local/bin"
