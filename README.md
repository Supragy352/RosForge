# RosForge

**RosForge** is a local-first desktop node-graph IDE for **ROS 2 Jazzy** (Tauri 2 + React 18 + TypeScript + Rust). Design packages, nodes, topics, services, actions, parameters, timers, QoS profiles, and launch files visually—then generate clean, idiomatic `ament_python` and `ament_cmake` (C++) packages while preserving your hand-written callback logic across regenerations.

> **Current Status:** Milestones **M0 (Scaffolding)**, **M1 (Draw Graph → Generate)**, and **M2 (Build & Run + External Editor)** are complete.

---

## Key Capabilities (Implemented)

- **Visual ROS 2 Graph Canvas** — Sub-flow package frames, ROS node cards (`PY` / `C++`) with live running pulse, color-coded topic/service/action pills, drag-to-wire connections, drop-on-empty-canvas topic creation, double-click quick-add, right-click node menu, ELK auto-layout, Minimap, and `Ctrl+F` search.
- **Full Inspector & Interface Catalog** — Edit package metadata, launch files, node parameters (typed + validated), timers (`ms` / `Hz`), QoS presets/custom profiles, and browse live `ros2 interface` types with offline caching.
- **Live Validation & Build Diagnostics** — Instant ROS 2 naming checks, duplicate detection, interface & parameter type checks (errors block generation), QoS mismatch warnings, plus GCC/Clang/CMake/Python/colcon build error parsing with clickable jump-to-editor (`code -g {file}:{line}`).
- **Deterministic Code Generation & Protected Regions** — Generates buildable `ament_python` and `-Wall -Wextra -Wpedantic`-clean `ament_cmake` C++ packages with unified diff preview and `# >>> rosforge:user <id>` / `// >>> rosforge:user <id>` blocks that preserve your code across renames and regenerations.
- **Integrated Build & Run (`Ctrl+B` / `F5`)** — Streaming ANSI-colored `colcon build --symlink-install`, process-group `SIGINT` cancel, workspace clean, per-run tabs (`ros2 launch`, `ros2 run`, Run Whole Project) with node-prefix and log-level filters.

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
# One-time setup: installs Tauri 2 system libs, ROS 2 Jazzy, colcon, Node 22, pnpm, Rust
bash scripts/setup_linux_jazzy.sh

# Install JS dependencies and launch RosForge
pnpm install
pnpm tauri dev
```

> **Note (NVIDIA + Wayland):** If the WebKitGTK window appears blank on an NVIDIA Wayland session, launch with `WEBKIT_DISABLE_DMABUF_RENDERER=1 pnpm tauri dev`.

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

### 4. Run Tests

```bash
# Rust backend tests (includes live `colcon build` verification under ROS 2 Jazzy)
cargo test --manifest-path src-tauri/Cargo.toml

# Frontend TypeScript check, production bundle & unit tests
pnpm build
pnpm test
```

---

## Architecture at a Glance

- **Rust Backend (`src-tauri/src/`)** owns the canonical project model (`.rosforge.json`), validation, ROS 2 environment/interface discovery, and deterministic `minijinja` code generation.
- **TypeScript IPC (`src/bindings.ts`)** is auto-generated from Rust types via `tauri-specta`—never hand-edited.
- **React Frontend (`src/`)** renders the `@xyflow/react` v12 canvas, Zustand + `zundo` undo/redo store, inspector panels, and codegen diff modal.
