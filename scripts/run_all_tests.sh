#!/usr/bin/env bash
# Runs the complete RosForge unit and integration test suite:
#   1. Frontend TypeScript typecheck (`pnpm typecheck`)
#   2. Frontend Vitest unit, React UI, ELK layout & tracker tests (`pnpm test`)
#   3. Rust backend unit, insta snapshot & ROS 2 Jazzy workspace integration tests (`cargo test`)
#   4. End-to-end ROS 2 Jazzy colcon build + ros2 launch smoke test (`scripts/ci_build.sh`)
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export CMAKE_BUILD_PARALLEL_LEVEL="${CMAKE_BUILD_PARALLEL_LEVEL:-2}"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

RUN_CI_SMOKE=1
for arg in "$@"; do
  case "$arg" in
    --skip-ci-smoke)
      RUN_CI_SMOKE=0
      ;;
  esac
done

echo "=== [1/4] Frontend TypeScript typecheck ==="
pnpm typecheck

echo "=== [2/4] Frontend Vitest unit & UI integration tests ==="
pnpm test

echo "=== [3/4] Rust backend unit, snapshot & ROS 2 integration tests ==="
cargo test --manifest-path "$REPO_ROOT/src-tauri/Cargo.toml"

if [ "$RUN_CI_SMOKE" -eq 1 ]; then
  if [ -f /opt/ros/jazzy/setup.bash ] || command -v docker >/dev/null 2>&1; then
    echo "=== [4/4] End-to-end ROS 2 Jazzy colcon build & launch smoke test ==="
    bash "$REPO_ROOT/scripts/ci_build.sh"
  else
    echo "=== [4/4] Skipping scripts/ci_build.sh (neither /opt/ros/jazzy/setup.bash nor docker found) ==="
  fi
fi

echo "=== All RosForge unit and integration tests PASSED ==="
