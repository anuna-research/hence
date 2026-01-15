.PHONY: all build test install uninstall clean help

all: build

# Build standalone executable
build:
	raco exe -o hence main.rkt

# Run tests
test:
	raco test tests/

# Install as raco package (creates 'hence' command)
install:
	raco pkg install --link .

# Uninstall package
uninstall:
	raco pkg remove hence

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
	@echo "  make build    - Build standalone executable"
	@echo "  make test     - Run test suite"
	@echo "  make install  - Install as raco package"
	@echo "  make uninstall- Remove raco package"
	@echo "  make clean    - Remove build artifacts"
	@echo ""
	@echo "After 'make build', run: ./hence help"
	@echo "After 'make install', run: hence help"
