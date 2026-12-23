# RosForge — Zero-config developer Makefile
# Run `make` to launch the desktop IDE, or `make help` to see all targets.

SHELL := /bin/bash
export PATH := $(HOME)/.cargo/bin:$(HOME)/.local/bin:$(PATH)

UNAME_S := $(shell uname -s)
ifeq ($(UNAME_S),Linux)
export WEBKIT_DISABLE_DMABUF_RENDERER ?= 1
endif

.DEFAULT_GOAL := dev
.PHONY: dev run deps build test test-fast tracker dashboard status bindings docs setup clean help

## Default: install JS deps if missing and launch RosForge desktop IDE
dev: deps
	pnpm tauri dev

## Alias for `make dev`
run: dev

## Ensure node_modules are installed
deps:
	@if [ ! -f node_modules/.modules.yaml ]; then \
		echo "==> Installing frontend dependencies (pnpm install)..."; \
		pnpm install; \
	fi

## Build release desktop application bundle
build: deps
	pnpm tauri build

## Run full unit, UI, Rust snapshot, and ROS 2 Jazzy integration suite
test: deps
	bash scripts/run_all_tests.sh

## Fast unit-only check (TypeScript + Vitest + Rust lib unit tests)
test-fast: deps
	pnpm typecheck
	pnpm test
	cargo test --manifest-path src-tauri/Cargo.toml --lib

## Start the interactive Issue Dashboard & Kanban board (http://127.0.0.1:4175)
tracker:
	node scripts/tracker.mjs serve

## Alias for `make tracker`
dashboard: tracker

## Print CLI milestone progress & issue tracker summary
status:
	@node scripts/tracker.mjs summary

## Regenerate TypeScript IPC bindings (`src/bindings.ts`) from Rust types
bindings:
	cargo test --manifest-path src-tauri/Cargo.toml export_ts_bindings_succeeds

## Start the Astro Starlight documentation site locally
docs:
	pnpm --dir docs install
	pnpm docs:dev

## One-time Ubuntu 24.04 toolchain + ROS 2 Jazzy provisioning
setup:
	bash scripts/setup_linux_jazzy.sh
	pnpm install

## Remove frontend dist/ and Rust target/ build caches
clean:
	rm -rf dist
	cargo clean --manifest-path src-tauri/Cargo.toml

## List all available Makefile commands
help:
	@echo ""
	@echo "RosForge Makefile Targets:"
	@echo "  make            Launch RosForge desktop IDE (auto-configures PATH & NVIDIA WebKitGTK)"
	@echo "  make build      Build release desktop binary/bundle (pnpm tauri build)"
	@echo "  make test       Run all unit + integration + ROS 2 Jazzy smoke tests"
	@echo "  make test-fast  Run fast TypeScript + Vitest + Rust lib unit tests"
	@echo "  make tracker    Serve browser Kanban Issue Dashboard at http://127.0.0.1:4175"
	@echo "  make status     Show CLI milestone & task progress summary"
	@echo "  make bindings   Regenerate src/bindings.ts via tauri-specta"
	@echo "  make docs       Run local documentation site"
	@echo "  make setup      Provision Ubuntu 24.04 (Tauri libs, ROS 2 Jazzy, Node 22, Rust)"
	@echo "  make clean      Clean dist/ and src-tauri/target/"
	@echo ""
