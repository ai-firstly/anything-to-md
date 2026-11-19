# Anything-to-MD (Rust) Makefile
# Usage:
#   make help
#   make release
#   make release FEATURES=ocr-onnx-coreml
#   make ci

SHELL := /usr/bin/env bash
CARGO ?= cargo
FEATURES ?=
FEATURE_FLAGS := $(if $(strip $(FEATURES)),--features $(FEATURES),)

.DEFAULT_GOAL := help

.PHONY: help build release \
	build-ocr build-ocr-coreml build-ocr-cuda \
	build-whisper build-whisper-metal build-whisper-cuda build-full \
	install install-ocr install-full uninstall \
	check check-ocr test test-verbose lint fmt fmt-check ci \
	doctor formats mcp doc clean

help: ## Show available make targets
	@echo "Anything-to-MD (Rust) — Build & Development Targets"
	@echo ""
	@echo "Tip: Pass FEATURES=<feat1,feat2> to build/install with custom Cargo features."
	@echo "     Example: make release FEATURES=ocr-onnx-coreml"
	@echo ""
	@awk 'BEGIN {FS = ":.*## "} /^[a-zA-Z0-9_-]+:.*## / {printf "  \033[36m%-22s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)

# ---------------------------------------------------------------------------
# Build Targets
# ---------------------------------------------------------------------------

build: ## Build debug binaries (optional: FEATURES=...)
	$(CARGO) build $(FEATURE_FLAGS)

release: ## Build optimized release binaries (optional: FEATURES=...)
	$(CARGO) build --release $(FEATURE_FLAGS)

build-ocr: ## Build release with native ONNX PaddleOCR (oar-ocr)
	$(CARGO) build --release --features ocr-onnx

build-ocr-coreml: ## Build release with native ONNX PaddleOCR + macOS CoreML
	$(CARGO) build --release --features ocr-onnx-coreml

build-ocr-cuda: ## Build release with native ONNX PaddleOCR + CUDA
	$(CARGO) build --release --features ocr-onnx-cuda

build-whisper: ## Build release with native Whisper (requires cmake + C++ toolchain)
	$(CARGO) build --release --features whisper

build-whisper-metal: ## Build release with native Whisper + Apple Metal GPU
	$(CARGO) build --release --features whisper-metal

build-whisper-cuda: ## Build release with native Whisper + NVIDIA CUDA GPU
	$(CARGO) build --release --features whisper-cuda

build-full: ## Build release with full native AI stack (ocr-onnx + whisper)
	$(CARGO) build --release --features full

# ---------------------------------------------------------------------------
# Install Targets
# ---------------------------------------------------------------------------

install: ## Install binaries (anything-to-md, atmd, anything-to-md-mcp) into ~/.cargo/bin
	$(CARGO) install --path . --force $(FEATURE_FLAGS)

install-ocr: ## Install binaries with native ONNX OCR enabled
	$(CARGO) install --path . --force --features ocr-onnx

install-full: ## Install binaries with full native AI stack enabled
	$(CARGO) install --path . --force --features full

uninstall: ## Uninstall anything-to-md binaries from ~/.cargo/bin
	$(CARGO) uninstall anything-to-md

# ---------------------------------------------------------------------------
# Quality, Testing & CI
# ---------------------------------------------------------------------------

check: ## Type-check all targets with default features
	$(CARGO) check --all-targets $(FEATURE_FLAGS)

check-ocr: ## Type-check with optional ocr-onnx feature enabled
	$(CARGO) check --all-targets --features ocr-onnx

test: ## Run all unit and integration tests
	$(CARGO) test $(FEATURE_FLAGS)

test-verbose: ## Run all tests with stdout/stderr shown
	$(CARGO) test $(FEATURE_FLAGS) -- --nocapture

lint: ## Run clippy on all targets treating warnings as errors
	$(CARGO) clippy --all-targets $(FEATURE_FLAGS) -- -D warnings

fmt: ## Format Rust source code with rustfmt
	$(CARGO) fmt --all

fmt-check: ## Verify source formatting without modifying files
	$(CARGO) fmt --all -- --check

ci: fmt-check lint test ## Run full local CI pipeline (fmt-check + clippy + test)

# ---------------------------------------------------------------------------
# Run & Diagnostics
# ---------------------------------------------------------------------------

doctor: ## Inspect compiled features and detected external backends
	$(CARGO) run --quiet --bin anything-to-md $(FEATURE_FLAGS) -- doctor

formats: ## Print table of supported file formats
	$(CARGO) run --quiet --bin anything-to-md $(FEATURE_FLAGS) -- formats

mcp: ## Start MCP stdio server (for manual testing / piping)
	$(CARGO) run --quiet --bin anything-to-md-mcp $(FEATURE_FLAGS)

doc: ## Build and open Rust API documentation
	$(CARGO) doc --no-deps --open

clean: ## Remove build artifacts in target/
	$(CARGO) clean
