#!/usr/bin/env python3
"""Post-completion test verification and automatic git commit hook for RosForge."""

from __future__ import annotations

import contextlib
import datetime
import fcntl
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from typing import Any, Iterator

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[@-~]")
USER_REQ_RE = re.compile(r"<user_request>\s*(.*?)\s*</user_request>", re.DOTALL | re.IGNORECASE)
TAG_BLOCK_RE = re.compile(
    r"<(?:t3_code_instructions|runtime_info|context_summary)>.*?</(?:t3_code_instructions|runtime_info|context_summary)>",
    re.DOTALL | re.IGNORECASE,
)
RESUME_BOILERPLATE_RE = re.compile(r"^continue where you left off\b", re.IGNORECASE)


def extract_user_summary(raw_input: Any) -> str:
    if not raw_input or not isinstance(raw_input, str):
        return ""
    matches = USER_REQ_RE.findall(raw_input)
    candidate = matches[-1] if matches else TAG_BLOCK_RE.sub(" ", raw_input)
    cleaned = " ".join(candidate.split()).strip()
    if not cleaned or RESUME_BOILERPLATE_RE.match(cleaned):
        return ""
    max_len = 56
    if len(cleaned) <= max_len:
        return cleaned
    clipped = cleaned[: max_len - 3].rsplit(" ", 1)[0].strip()
    if not clipped:
        clipped = cleaned[: max_len - 3]
    return f"{clipped}..."


def resolve_git_identity_args(worktree: str) -> list[str]:
    name_proc = subprocess.run(
        ["git", "-C", worktree, "config", "--get", "user.name"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    email_proc = subprocess.run(
        ["git", "-C", worktree, "config", "--get", "user.email"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    name = (name_proc.stdout or "").strip() if name_proc.returncode == 0 else ""
    email = (email_proc.stdout or "").strip() if email_proc.returncode == 0 else ""
    if name and email:
        return []

    log_proc = subprocess.run(
        ["git", "-C", worktree, "log", "-1", "--format=%an%n%ae"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if log_proc.returncode == 0:
        lines = [ln.strip() for ln in (log_proc.stdout or "").splitlines() if ln.strip()]
        if len(lines) >= 2:
            name = name or lines[0]
            email = email or lines[1]

    name = name or "RosForge Hook"
    email = email or "noreply@rosforge.local"
    return ["-c", f"user.name={name}", "-c", f"user.email={email}"]


def build_commit_message(changed_files: list[str], payload: dict[str, Any] | None) -> tuple[str, str | None]:
    explicit_msg = os.environ.get("ROSFORGE_COMMIT_MSG", "").strip()
    if explicit_msg:
        return explicit_msg, None

    count = len(changed_files)
    file_word = "file" if count == 1 else "files"
    prompt_summary = extract_user_summary((payload or {}).get("lastUserInput", ""))

    if prompt_summary:
        subject = f"chore(auto): {prompt_summary}"
    elif count <= 3:
        joined = ", ".join(changed_files)
        if len(joined) <= 44:
            subject = f"chore(auto): update {joined}"
        else:
            subject = f"chore(auto): commit verified changes ({count} {file_word})"
    else:
        subject = f"chore(auto): commit verified changes ({count} {file_word})"

    preview = "\n".join(f"- {path}" for path in changed_files[:15])
    extra = f"\n- ... and {count - 15} more" if count > 15 else ""
    body = f"Verified by post-completion unit and integration tests ({count} {file_word}).\n\n{preview}{extra}"
    return subject, body


def auto_commit(
    worktree: str,
    payload: dict[str, Any] | None,
    commit_enabled: bool,
) -> tuple[bool, str | None, str | None]:
    if not commit_enabled:
        return False, None, None

    inside = subprocess.run(
        ["git", "-C", worktree, "rev-parse", "--is-inside-work-tree"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if inside.returncode != 0 or (inside.stdout or "").strip() != "true":
        return False, None, None

    status_proc = subprocess.run(
        ["git", "-C", worktree, "status", "--porcelain"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if status_proc.returncode != 0:
        err = (status_proc.stderr or status_proc.stdout or "git status failed").strip()
        return False, None, err

    if not (status_proc.stdout or "").strip():
        sys.stderr.write("[post-completion-hook] Working tree clean; nothing to commit.\n")
        return False, None, None

    add_proc = subprocess.run(
        ["git", "-C", worktree, "add", "-A"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if add_proc.returncode != 0:
        err = (add_proc.stderr or add_proc.stdout or "git add -A failed").strip()
        return False, None, err

    staged_proc = subprocess.run(
        ["git", "-C", worktree, "diff", "--cached", "--name-only"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if staged_proc.returncode != 0:
        err = (staged_proc.stderr or staged_proc.stdout or "git diff --cached failed").strip()
        return False, None, err

    changed_files = [ln.strip() for ln in (staged_proc.stdout or "").splitlines() if ln.strip()]
    if not changed_files:
        sys.stderr.write("[post-completion-hook] No staged changes after git add; skipping commit.\n")
        return False, None, None

    identity_args = resolve_git_identity_args(worktree)
    subject, body = build_commit_message(changed_files, payload)
    commit_cmd = ["git", "-C", worktree, *identity_args, "commit", "--no-gpg-sign", "-m", subject]
    if body:
        commit_cmd.extend(["-m", body])

    commit_proc = subprocess.run(
        commit_cmd,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    if commit_proc.returncode != 0:
        err = (commit_proc.stderr or commit_proc.stdout or "git commit failed").strip()
        return False, None, err

    sha_proc = subprocess.run(
        ["git", "-C", worktree, "rev-parse", "--short", "HEAD"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
    )
    commit_sha = (sha_proc.stdout or "").strip() or None
    sys.stderr.write(f"[post-completion-hook] Committed verified changes ({commit_sha}): {subject}\n")
    return True, commit_sha, None


def emit_stop() -> None:
    sys.stdout.write(json.dumps({"decision": "stop"}) + "\n")
    sys.stdout.flush()


def main() -> int:
    repo_root = os.environ.get("ROSFORGE_REPO_ROOT") or os.path.abspath(
        os.path.join(os.path.dirname(__file__), "..")
    )
    worktree = os.environ.get("ROSFORGE_HOOK_WORKTREE", "").strip() or repo_root
    test_cmd = os.environ.get("ROSFORGE_HOOK_TEST_CMD", "").strip()
    max_retries = int(os.environ.get("ROSFORGE_HOOK_MAX_RETRIES", "3"))
    explicit_log = os.environ.get("ROSFORGE_HOOK_LOG_PATH", "").strip()
    default_log = os.path.join(
        os.path.expanduser("~"), ".cache", "rosforge", "post-completion-hook.log"
    )

    skip_commit = os.environ.get("ROSFORGE_HOOK_SKIP_COMMIT", "").strip() == "1"
    force_commit = os.environ.get("ROSFORGE_HOOK_FORCE_COMMIT", "").strip() == "1"
    commit_enabled = (not skip_commit) and ((not test_cmd) or force_commit)

    args = sys.argv[1:]
    direct_flag = False
    if args and args[0] == "--direct":
        direct_flag = True
        args = args[1:]

    @contextlib.contextmanager
    def worktree_lock() -> Iterator[None]:
        real_wt = os.path.realpath(worktree)
        real_repo = os.path.realpath(repo_root)
        # Avoid self-deadlock when `run_all_tests.sh` runs synthetic Vitest hook tests against repo_root.
        if test_cmd and real_wt == real_repo:
            yield
            return
        digest = hashlib.sha1(real_wt.encode("utf-8")).hexdigest()[:12]
        lock_path = os.path.join(
            tempfile.gettempdir(), f"rosforge-post-completion-{digest}.lock"
        )
        fh = open(lock_path, "w", encoding="utf-8")
        try:
            fcntl.flock(fh.fileno(), fcntl.LOCK_EX)
            yield
        finally:
            try:
                fcntl.flock(fh.fileno(), fcntl.LOCK_UN)
            except OSError:
                pass
            fh.close()

    def write_audit(
        mode: str,
        exit_code: int,
        duration_ms: int,
        decision: str,
        payload: dict[str, Any] | None = None,
        committed: bool = False,
        commit_sha: str | None = None,
    ) -> None:
        if test_cmd and not explicit_log:
            return
        target = explicit_log or default_log
        try:
            os.makedirs(os.path.dirname(target), exist_ok=True)
            record = {
                "ts": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                "mode": mode,
                "conversationId": (payload or {}).get("conversationId"),
                "executionNum": (payload or {}).get("executionNum", 0),
                "exitCode": exit_code,
                "durationMs": duration_ms,
                "decision": decision,
                "committed": bool(committed),
                "commitSha": commit_sha,
            }
            with open(target, "a", encoding="utf-8") as fh:
                fh.write(json.dumps(record) + "\n")
        except OSError:
            pass

    def build_test_cmd() -> list[str]:
        if test_cmd:
            return ["bash", "-c", test_cmd]
        return ["bash", os.path.join(repo_root, "scripts", "run_all_tests.sh"), *args]

    def build_test_env() -> dict[str, str]:
        env = dict(os.environ)
        if not test_cmd:
            for key in list(env.keys()):
                if key.startswith("ROSFORGE_HOOK_") or key == "ROSFORGE_COMMIT_MSG":
                    env.pop(key, None)
        return env

    def run_direct_or_settle(mode_name: str) -> int:
        with worktree_lock():
            t0 = time.monotonic()
            proc = subprocess.run(build_test_cmd(), cwd=worktree, env=build_test_env())
            if proc.returncode != 0:
                duration_ms = int((time.monotonic() - t0) * 1000)
                write_audit(
                    mode_name,
                    proc.returncode,
                    duration_ms,
                    "fail",
                    committed=False,
                    commit_sha=None,
                )
                return proc.returncode

            committed, commit_sha, commit_err = auto_commit(worktree, None, commit_enabled)
            duration_ms = int((time.monotonic() - t0) * 1000)
            if commit_err:
                sys.stderr.write(f"[post-completion-hook] Auto-commit failed: {commit_err}\n")
                write_audit(
                    mode_name,
                    1,
                    duration_ms,
                    "commit_fail",
                    committed=False,
                    commit_sha=None,
                )
                return 1

            write_audit(
                mode_name,
                0,
                duration_ms,
                "pass",
                committed=committed,
                commit_sha=commit_sha,
            )
            return 0

    if direct_flag or sys.stdin.isatty():
        return run_direct_or_settle("direct")

    raw_stdin = sys.stdin.read()
    if not raw_stdin.strip():
        return run_direct_or_settle("settle")

    try:
        payload = json.loads(raw_stdin)
    except json.JSONDecodeError as exc:
        sys.stderr.write(f"[post-completion-hook] Invalid stdin JSON ({exc}); allowing stop.\n")
        emit_stop()
        return 0

    termination_reason = payload.get("terminationReason", "NO_TOOL_CALL")
    fully_idle = payload.get("fullyIdle", True)
    execution_num = int(payload.get("executionNum", 0) or 0)

    # Do not run tests or commit mid-turn when waiting on background tasks/subagents or on aborts/errors.
    if fully_idle is False or termination_reason != "NO_TOOL_CALL":
        emit_stop()
        return 0

    with worktree_lock():
        sys.stderr.write("[post-completion-hook] Running unit and integration test suite...\n")
        t0 = time.monotonic()
        proc = subprocess.run(
            build_test_cmd(),
            cwd=worktree,
            env=build_test_env(),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )

        if proc.returncode == 0:
            sys.stderr.write("[post-completion-hook] All unit and integration tests passed.\n")
            committed, commit_sha, commit_err = auto_commit(worktree, payload, commit_enabled)
            duration_ms = int((time.monotonic() - t0) * 1000)

            if commit_err:
                sys.stderr.write(f"[post-completion-hook] Auto-commit failed: {commit_err}\n")
                if execution_num >= max_retries:
                    write_audit(
                        "stop_hook",
                        1,
                        duration_ms,
                        "stop_max_retries",
                        payload,
                        committed=False,
                    )
                    emit_stop()
                    return 0
                write_audit("stop_hook", 1, duration_ms, "continue", payload, committed=False)
                clean_commit_err = ANSI_RE.sub("", commit_err)
                reason = (
                    f"Post-completion tests passed, but automatic git commit failed "
                    f"(attempt {execution_num + 1}/{max_retries}). Resolve the git commit issue before completing:\n\n"
                    f"{clean_commit_err}"
                )
                sys.stdout.write(json.dumps({"decision": "continue", "reason": reason}) + "\n")
                sys.stdout.flush()
                return 0

            write_audit(
                "stop_hook",
                0,
                duration_ms,
                "stop",
                payload,
                committed=committed,
                commit_sha=commit_sha,
            )
            emit_stop()
            return 0

        duration_ms = int((time.monotonic() - t0) * 1000)
        clean_output = ANSI_RE.sub("", proc.stdout or "").strip()
        tail_chars = 4000
        snippet = clean_output[-tail_chars:] if len(clean_output) > tail_chars else clean_output

        if execution_num >= max_retries:
            sys.stderr.write(
                f"[post-completion-hook] Tests failed (exit {proc.returncode}), but max retries ({max_retries}) reached; allowing stop.\n"
            )
            write_audit(
                "stop_hook",
                proc.returncode,
                duration_ms,
                "stop_max_retries",
                payload,
                committed=False,
            )
            emit_stop()
            return 0

        write_audit("stop_hook", proc.returncode, duration_ms, "continue", payload, committed=False)
        reason = (
            f"Post-completion hook failed: unit/integration tests exited with code {proc.returncode} "
            f"(attempt {execution_num + 1}/{max_retries}). Fix the failing tests before completing the task:\n\n"
            f"{snippet}"
        )
        sys.stdout.write(json.dumps({"decision": "continue", "reason": reason}) + "\n")
        sys.stdout.flush()
        return 0


if __name__ == "__main__":
    sys.exit(main())
