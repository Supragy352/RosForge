#!/usr/bin/env bash
# End-to-end ROS 2 Jazzy smoke test for RosForge:
#   1. Generates the example workspace (py_pubsub + cpp_pubsub) via RosForge codegen
#   2. Runs `colcon build --symlink-install`
#   3. Runs `ros2 launch` for each generated package briefly and verifies clean startup
#
# Runs natively when /opt/ros/jazzy/setup.bash is installed (e.g. Ubuntu 24.04 / WSL),
# or falls back to `docker run ros:jazzy` when --docker is passed or local ROS is absent.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
USE_DOCKER=0
if [ "${1:-}" = "--docker" ]; then
  USE_DOCKER=1
fi

WS_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rosforge-ci-ws.XXXXXX")"
cleanup() {
  rm -rf "$WS_DIR"
}
trap cleanup EXIT

echo "=== [1/3] Generating example workspace into $WS_DIR ==="
cargo run --manifest-path "$REPO_ROOT/src-tauri/Cargo.toml" --bin generate_example -- "$WS_DIR"

# Inner script executed either locally (when ROS 2 Jazzy is installed) or inside ros:jazzy Docker.
run_ros_checks() {
  local ws="$1"
  set -euo pipefail

  echo "=== [2/3] Building generated packages with colcon ==="
  set +u
  # shellcheck disable=SC1091
  source /opt/ros/jazzy/setup.bash
  set -u

  cd "$ws"
  colcon build --symlink-install --packages-select py_pubsub cpp_pubsub

  set +u
  # shellcheck disable=SC1091
  source "$ws/install/setup.bash"
  set -u

  echo "=== [3/3] Smoke-testing ros2 launch for each package ==="
  export ROS_DOMAIN_ID=42
  export PYTHONUNBUFFERED=1

  local pairs=(
    "py_pubsub:py_pubsub.launch.py:Node talker initialized"
    "cpp_pubsub:cpp_pubsub.launch.py:Node listener initialized"
  )

  for entry in "${pairs[@]}"; do
    IFS=':' read -r pkg launch_file expected_log <<< "$entry"
    local log_file="$ws/${pkg}_launch.log"
    echo "--- Launching ${pkg} ${launch_file} (5s smoke test) ---"

    set +e
    timeout --foreground -s INT 5s ros2 launch "$pkg" "$launch_file" >"$log_file" 2>&1
    local rc=$?
    set -e

    cat "$log_file"

    # timeout returns 124 when it sends SIGINT after 5s; 0 or 130 also indicate clean SIGINT shutdown.
    if [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ] && [ "$rc" -ne 130 ]; then
      echo "ERROR: ros2 launch ${pkg} ${launch_file} failed with exit code ${rc}" >&2
      return 1
    fi

    if grep -Eq "Traceback \(most recent call last\)|process has died" "$log_file"; then
      echo "ERROR: Crash detected in ${pkg} launch log" >&2
      return 1
    fi

    if ! grep -Fq "$expected_log" "$log_file"; then
      echo "ERROR: Expected log line '${expected_log}' not found for ${pkg}" >&2
      return 1
    fi

    echo "PASS: ${pkg} launched and logged '${expected_log}'"
  done

  echo "=== RosForge ROS 2 Jazzy smoke test PASSED ==="
}

if [ "$USE_DOCKER" -eq 0 ] && [ -f /opt/ros/jazzy/setup.bash ]; then
  run_ros_checks "$WS_DIR"
elif command -v docker >/dev/null 2>&1; then
  echo "Local /opt/ros/jazzy/setup.bash not found (or --docker requested); running in ros:jazzy container..."
  docker run --rm \
    -v "$WS_DIR:/ws" \
    -w /ws \
    ros:jazzy \
    bash -lc '
      set -euo pipefail
      apt-get update -qq >/dev/null
      apt-get install -y -qq --no-install-recommends \
        ros-jazzy-example-interfaces \
        ros-jazzy-action-tutorials-interfaces \
        python3-colcon-common-extensions >/dev/null
      set +u
      source /opt/ros/jazzy/setup.bash
      set -u
      colcon build --symlink-install --packages-select py_pubsub cpp_pubsub
      set +u
      source /ws/install/setup.bash
      set -u
      export ROS_DOMAIN_ID=42
      export PYTHONUNBUFFERED=1
      for entry in "py_pubsub:py_pubsub.launch.py:Node talker initialized" "cpp_pubsub:cpp_pubsub.launch.py:Node listener initialized"; do
        IFS=":" read -r pkg launch_file expected_log <<< "$entry"
        log_file="/ws/${pkg}_launch.log"
        set +e
        timeout --foreground -s INT 5s ros2 launch "$pkg" "$launch_file" >"$log_file" 2>&1
        rc=$?
        set -e
        cat "$log_file"
        if [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ] && [ "$rc" -ne 130 ]; then
          echo "ERROR: ros2 launch ${pkg} failed with rc=${rc}" >&2
          exit 1
        fi
        if grep -Eq "Traceback \(most recent call last\)|process has died" "$log_file"; then
          echo "ERROR: Crash detected in ${pkg} launch log" >&2
          exit 1
        fi
        grep -Fq "$expected_log" "$log_file"
      done
      echo "=== Docker ros:jazzy smoke test PASSED ==="
    '
else
  echo "ERROR: Neither /opt/ros/jazzy/setup.bash nor docker is available." >&2
  exit 1
fi
