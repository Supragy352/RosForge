#!/usr/bin/env bash
# Post-completion verification & auto-commit hook entry point for RosForge.
#
# Supports two execution modes:
#   1. Agent Lifecycle `Stop` Hook Mode (configured in `.agents/hooks.json`):
#      Reads the JSON `Stop` event payload from stdin, runs all unit and integration
#      tests when a task finishes (`terminationReason == "NO_TOOL_CALL"` and
#      `fullyIdle == true`), automatically stages and `git commit`s any uncommitted
#      changes once tests pass, appends an audit entry to
#      `${ROSFORGE_HOOK_LOG_PATH:-$HOME/.cache/rosforge/post-completion-hook.log}`,
#      and outputs strict protojson `StopHookResult` on stdout:
#        - `{"decision": "stop"}` when tests pass (and auto-commit succeeds or tree is clean)
#        - `{"decision": "continue", "reason": "..."}` when tests or git commit fail
#          (up to `ROSFORGE_HOOK_MAX_RETRIES`, default 3, to prevent infinite loops)
#   2. Direct CLI / T3 Settle Mode (`--direct`, TTY stdin, or empty stdin):
#      Streams `scripts/run_all_tests.sh` directly, auto-commits uncommitted changes
#      if tests pass, records an audit entry, and exits with its status code.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin:$PATH"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ROSFORGE_REPO_ROOT="$REPO_ROOT"

exec python3 -B "$REPO_ROOT/scripts/post_completion_hook.py" "$@"
