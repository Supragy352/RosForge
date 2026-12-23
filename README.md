# RosForge

**RosForge** is a local-first desktop node-graph IDE for **ROS 2 Jazzy** (Tauri 2 + React 18 + TypeScript + Rust). Design packages, nodes, topics, services, actions, parameters, timers, QoS profiles, and launch files visually—then generate clean, idiomatic `ament_python` and `ament_cmake` (C++) packages while preserving your hand-written callback logic across regenerations.

> **Current Status:** Milestones **M0 (Scaffolding)**, **M1 (Draw Graph → Generate)**, **M2 (Build & Run + External Editor)**, and **M3 (No-Code Behavior Templates)**—plus native **Windows Host + WSL2 Backend** support—are complete (`44/64` spec features done).

---

## Key Capabilities (Implemented)

- **Visual ROS 2 Graph Canvas** — Sub-flow package frames, ROS node cards (`PY` / `C++`) with live running pulse, color-coded topic/service/action pills, drag-to-wire connections, drop-on-empty-canvas topic creation, double-click quick-add, right-click node menu, ELK auto-layout, Minimap, and `Ctrl+F` search.
- **Full Inspector & Interface Catalog** — Edit package metadata, launch files, node parameters (typed + validated), timers (`ms` / `Hz`), QoS presets/custom profiles, and browse live `ros2 interface` types with offline caching.
- **No-Code Behavior Templates (M3)** — Attach `Log Message`, `Republish` (with optional Hz throttle), `Publish Constant`, `Waveform` (`counter` / `sine` / `ramp`), `Field Math`, `Threshold`, `Echo Service`, and `Fake Action` behaviors with `ros2 interface show` field-tree pickers, emitting buildable Python & C++ alongside preserved `rosforge:user` regions.
- **Live Validation & Build Diagnostics** — Instant ROS 2 naming checks, duplicate detection, interface & parameter type checks (errors block generation), QoS mismatch warnings, plus GCC/Clang/CMake/Python/colcon build error parsing with clickable jump-to-editor (`code -g {file}:{line}`).
- **Deterministic Code Generation & Protected Regions** — Generates buildable `ament_python` and `-Wall -Wextra -Wpedantic`-clean `ament_cmake` C++ packages with unified diff preview and `# >>> rosforge:user <id>` / `// >>> rosforge:user <id>` blocks that preserve your code across renames and regenerations.
- **Integrated Build & Run (`Ctrl+B` / `F5`)** — Streaming ANSI-colored `colcon build --symlink-install`, process-group `SIGINT` cancel, workspace clean, per-run tabs (`ros2 launch`, `ros2 run`, Run Whole Project) with node-prefix and log-level filters.
- **Repo-Native Issue Dashboard & Kanban Tracker** — Built-in milestone progress CLI (`pnpm tracker summary`) and browser Kanban board (`pnpm tracker:serve`) backed by [`tracker/items.json`](tracker/items.json).

---

## Documentation

Browse the live documentation site at **[https://Supragy352.github.io/RosForge/](https://Supragy352.github.io/RosForge/)** or run it locally with `pnpm docs:dev`.

| Guide | Live Site | Local Source | What You'll Learn |
| --- | --- | --- | --- |
| **Docs Home** | [Home](https://Supragy352.github.io/RosForge/) | [`docs/src/content/docs/index.mdx`](docs/src/content/docs/index.mdx) | Documentation overview and workspace layout |
| **Getting Started** | [Getting Started](https://Supragy352.github.io/RosForge/guides/getting-started/) | [`docs/src/content/docs/guides/getting-started.md`](docs/src/content/docs/guides/getting-started.md) | Prerequisites, Ubuntu 24.04 / WSL2 + WSLg setup, launching RosForge, and ROS 2 health checks |
| **Feature Walkthrough** | [Feature Walkthrough](https://Supragy352.github.io/RosForge/guides/features/) | [`docs/src/content/docs/guides/features.md`](docs/src/content/docs/guides/features.md) | Complete tour of the IDE panels, canvas interactions, validation, codegen, protected regions, and shortcuts |
| **Tutorial: Simple Pub-Sub Example** | [Pub-Sub Tutorial](https://Supragy352.github.io/RosForge/tutorials/pubsub/) | [`docs/src/content/docs/tutorials/pubsub.md`](docs/src/content/docs/tutorials/pubsub.md) | Hands-on guide to building, generating, implementing, building with `colcon`, and running a Python → C++ `/chatter` pub-sub graph |
| **Specification (`SPEC.md`)** | [SPEC.md](https://github.com/Supragy352/RosForge/blob/main/SPEC.md) | [`SPEC.md`](SPEC.md) | Full product & technical architecture specification (M0–M6) |

---

## Quick Start

### 1. Run RosForge on Native Ubuntu 24.04 (ROS 2 Jazzy)

```bash
# One-time setup (if not provisioned yet): Tauri 2 libs, ROS 2 Jazzy, colcon, Node 22, pnpm, Rust
make setup

# Launch RosForge desktop IDE (auto-configures Cargo PATH & NVIDIA WebKitGTK env)
make
```

Other handy targets (`make help` for the full list): `make test`, `make tracker`, `make status`, `make build`.

### 2. Run Natively on Windows (WebView2 Host + WSL2 ROS 2 Jazzy Backend)

RosForge can run natively on Windows while routing all `ros2` and `colcon` commands into your WSL2 Ubuntu 24.04 + ROS 2 Jazzy distro (configure the distro in **Settings → WSL Distro** or `ROSFORGE_WSL_DISTRO`, default `RosForge-Ubuntu-24.04`):

```powershell
# Build native Windows binary (requires Rust MSVC toolchain + Node 22 + pnpm + WebView2)
.\scripts\run-windows.ps1 -Build

# Launch native Windows app
.\scripts\run-windows.ps1

# Or live HMR dev mode on Windows
.\scripts\run-windows.ps1 -Dev
```

### 3. Run via WSL2 + WSLg (Linux binary)

```powershell
# Fast prebuilt launch (~1-2s; pass -Rebuild after code changes)
.\scripts\run-fast.ps1

# Or live HMR dev server
wsl -d RosForge-Ubuntu-24.04 -- bash -lc 'cd /mnt/e/Dev/Robotics/RosForge && export CARGO_TARGET_DIR="$HOME/.cache/rosforge-target" && pnpm tauri dev'
```

### 4. Run Tests & Issue Dashboard

```bash
# Rust backend unit, snapshot & ROS 2 Jazzy integration tests
cargo test --manifest-path src-tauri/Cargo.toml

# Frontend TypeScript check, production bundle & Vitest unit/UI tests
pnpm build
pnpm test

# CLI milestone summary & interactive browser Kanban dashboard (http://127.0.0.1:4175)
pnpm tracker summary
pnpm tracker:serve
```

---

## Architecture at a Glance

- **Rust Backend (`src-tauri/src/`)** owns the canonical project model (`.rosforge.json`), validation, ROS 2 environment/interface discovery, and deterministic `minijinja` code generation.
- **TypeScript IPC (`src/bindings.ts`)** is auto-generated from Rust types via `tauri-specta`—never hand-edited.
- **React Frontend (`src/`)** renders the `@xyflow/react` v12 canvas, Zustand + `zundo` undo/redo store, inspector panels, and codegen diff modal.
