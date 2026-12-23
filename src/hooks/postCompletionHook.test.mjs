// @vitest-environment node
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..", "..");
const HOOKS_JSON_PATH = path.join(REPO_ROOT, ".agents", "hooks.json");
const HOOK_SCRIPT_PATH = path.join(REPO_ROOT, "scripts", "post_completion_hook.sh");
const RUN_ALL_SCRIPT_PATH = path.join(REPO_ROOT, "scripts", "run_all_tests.sh");

function hookEnv(overrides = {}) {
  const base = { ...process.env };
  for (const key of Object.keys(base)) {
    if (key.startsWith("ROSFORGE_HOOK_") || key === "ROSFORGE_COMMIT_MSG") {
      delete base[key];
    }
  }
  return { ...base, ...overrides };
}

function git(cwd, args, extraEnv = {}) {
  const res = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    env: { ...process.env, ...extraEnv },
  });
  if (res.status !== 0) {
    throw new Error(`git ${args.join(" ")} failed (${res.status}): ${res.stderr || res.stdout}`);
  }
  return res.stdout.trim();
}

describe("post-completion test & auto-commit hook (.agents/hooks.json & scripts/post_completion_hook.sh)", () => {
  it("registers a valid Stop lifecycle hook in .agents/hooks.json with adequate timeout", () => {
    expect(fs.existsSync(HOOKS_JSON_PATH)).toBe(true);
    expect(fs.existsSync(HOOK_SCRIPT_PATH)).toBe(true);
    expect(fs.existsSync(RUN_ALL_SCRIPT_PATH)).toBe(true);

    const hooksConfig = JSON.parse(fs.readFileSync(HOOKS_JSON_PATH, "utf8"));
    const entry = hooksConfig["post-completion-tests"];
    expect(entry).toBeDefined();
    expect(entry.enabled).toBe(true);
    expect(Array.isArray(entry.Stop)).toBe(true);
    expect(entry.Stop).toHaveLength(1);

    const handler = entry.Stop[0];
    expect(handler.type).toBe("command");
    expect(handler.timeout).toBeGreaterThanOrEqual(180);

    // Working directory of hooks.json is `.agents/`; verify relative command resolves to hook script
    const resolvedCmd = path.resolve(path.dirname(HOOKS_JSON_PATH), handler.command);
    expect(resolvedCmd).toBe(HOOK_SCRIPT_PATH);
  });

  it("runs tests on normal task completion (NO_TOOL_CALL) and emits strict stop JSON when passing", () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "rosforge-hook-pass-"));
    const markerFile = path.join(tmpDir, "ran.txt");
    const auditLogFile = path.join(tmpDir, "hook-audit.log");

    try {
      const payload = JSON.stringify({
        conversationId: "conv-1",
        hookEventName: "Stop",
        terminationReason: "NO_TOOL_CALL",
        fullyIdle: true,
        executionNum: 0,
        continuationActive: false,
      });

      const res = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: payload,
        encoding: "utf8",
        env: hookEnv({
          ROSFORGE_HOOK_LOG_PATH: auditLogFile,
          ROSFORGE_HOOK_TEST_CMD: `echo "noisy test stdout" && printf "ok" > "${markerFile}"`,
        }),
      });

      expect(res.status).toBe(0);
      expect(fs.existsSync(markerFile)).toBe(true);
      // Must NOT leak test stdout onto hook stdout (strict protojson contract)
      expect(res.stdout.trim()).toBe('{"decision": "stop"}');
      const parsed = JSON.parse(res.stdout);
      expect(Object.keys(parsed)).toEqual(["decision"]);
      expect(parsed.decision).toBe("stop");

      // Audit trail records the Stop hook run
      const auditRecord = JSON.parse(fs.readFileSync(auditLogFile, "utf8").trim());
      expect(auditRecord.mode).toBe("stop_hook");
      expect(auditRecord.conversationId).toBe("conv-1");
      expect(auditRecord.exitCode).toBe(0);
      expect(auditRecord.decision).toBe("stop");
      expect(auditRecord.committed).toBe(false);
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  it("auto-commits dirty changes after passing tests, handles clean trees as no-op, and never commits when tests fail", () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "rosforge-hook-git-"));
    const repoDir = path.join(tmpDir, "repo");
    const auditLogFile = path.join(tmpDir, "git-audit.log");
    fs.mkdirSync(repoDir, { recursive: true });

    try {
      git(repoDir, ["init"]);
      git(repoDir, ["config", "user.name", "Test User"]);
      git(repoDir, ["config", "user.email", "test@example.com"]);
      fs.writeFileSync(path.join(repoDir, "README.md"), "# Initial\n");
      git(repoDir, ["add", "README.md"]);
      git(repoDir, ["commit", "--no-gpg-sign", "-m", "initial commit"]);
      expect(git(repoDir, ["rev-list", "--count", "HEAD"])).toBe("1");

      // 1. Modify tracked file + add untracked file -> passing Stop hook must auto-commit
      fs.writeFileSync(path.join(repoDir, "README.md"), "# Updated\n");
      fs.writeFileSync(path.join(repoDir, "feature.ts"), "export const ok = true;\n");

      const wrappedPrompt = [
        "<t3_code_instructions>## Default mode</t3_code_instructions>",
        "<user_request>",
        "After every completion also git commit",
        "</user_request><runtime_info>harness info</runtime_info>",
      ].join("\n");

      const passPayload = JSON.stringify({
        conversationId: "conv-git-1",
        hookEventName: "Stop",
        lastUserInput: wrappedPrompt,
        terminationReason: "NO_TOOL_CALL",
        fullyIdle: true,
        executionNum: 0,
      });

      const passRes = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: passPayload,
        encoding: "utf8",
        env: hookEnv({
          ROSFORGE_HOOK_WORKTREE: repoDir,
          ROSFORGE_HOOK_FORCE_COMMIT: "1",
          ROSFORGE_HOOK_LOG_PATH: auditLogFile,
          ROSFORGE_HOOK_TEST_CMD: "echo all_tests_green && exit 0",
        }),
      });

      expect(passRes.status).toBe(0);
      // Strict protojson stdout preserved even when git commit runs
      expect(passRes.stdout.trim()).toBe('{"decision": "stop"}');
      expect(git(repoDir, ["status", "--porcelain"])).toBe("");
      expect(git(repoDir, ["rev-list", "--count", "HEAD"])).toBe("2");
      expect(git(repoDir, ["log", "-1", "--format=%s"])).toBe(
        "chore(auto): After every completion also git commit",
      );
      expect(git(repoDir, ["log", "-1", "--format=%b"])).toContain("feature.ts");

      const headShortSha = git(repoDir, ["rev-parse", "--short", "HEAD"]);
      const auditLines1 = fs.readFileSync(auditLogFile, "utf8").trim().split("\n").map((l) => JSON.parse(l));
      expect(auditLines1).toHaveLength(1);
      expect(auditLines1[0].committed).toBe(true);
      expect(auditLines1[0].commitSha).toBe(headShortSha);

      // 2. Running again on an already-clean working tree is a no-op (no empty commit or error)
      const cleanRes = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: passPayload,
        encoding: "utf8",
        env: hookEnv({
          ROSFORGE_HOOK_WORKTREE: repoDir,
          ROSFORGE_HOOK_FORCE_COMMIT: "1",
          ROSFORGE_HOOK_LOG_PATH: auditLogFile,
          ROSFORGE_HOOK_TEST_CMD: "exit 0",
        }),
      });

      expect(cleanRes.status).toBe(0);
      expect(cleanRes.stdout.trim()).toBe('{"decision": "stop"}');
      expect(git(repoDir, ["rev-list", "--count", "HEAD"])).toBe("2");
      const auditLines2 = fs.readFileSync(auditLogFile, "utf8").trim().split("\n").map((l) => JSON.parse(l));
      expect(auditLines2[1].committed).toBe(false);
      expect(auditLines2[1].commitSha).toBeNull();

      // 3. Dirty tree + failing test suite -> MUST NOT create a git commit
      fs.writeFileSync(path.join(repoDir, "broken.ts"), "syntax error;\n");
      const failRes = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: passPayload,
        encoding: "utf8",
        env: hookEnv({
          ROSFORGE_HOOK_WORKTREE: repoDir,
          ROSFORGE_HOOK_FORCE_COMMIT: "1",
          ROSFORGE_HOOK_LOG_PATH: auditLogFile,
          ROSFORGE_HOOK_TEST_CMD: "echo broken_suite && exit 1",
        }),
      });

      expect(failRes.status).toBe(0);
      expect(JSON.parse(failRes.stdout).decision).toBe("continue");
      expect(git(repoDir, ["rev-list", "--count", "HEAD"])).toBe("2");
      expect(git(repoDir, ["status", "--porcelain"])).toContain("broken.ts");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  it("emits continue decision with ANSI-stripped failure output when unit or integration tests fail", () => {
    const payload = JSON.stringify({
      conversationId: "conv-2",
      hookEventName: "Stop",
      terminationReason: "NO_TOOL_CALL",
      fullyIdle: true,
      executionNum: 0,
      continuationActive: false,
    });

    const res = spawnSync("bash", [HOOK_SCRIPT_PATH], {
      cwd: path.dirname(HOOKS_JSON_PATH),
      input: payload,
      encoding: "utf8",
      env: {
        ...process.env,
        ROSFORGE_HOOK_TEST_CMD: `printf "\\x1b[31mFAIL\\x1b[0m assertion failed in suite\\n" && exit 1`,
      },
    });

    expect(res.status).toBe(0);
    const parsed = JSON.parse(res.stdout);
    expect(parsed.decision).toBe("continue");
    expect(parsed.reason).toContain("attempt 1/3");
    expect(parsed.reason).toContain("FAIL assertion failed in suite");
    expect(parsed.reason).not.toContain("\x1b[");
  });

  it("skips running tests when background tasks are active (fullyIdle=false) or on user cancel / max retries", () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "rosforge-hook-skip-"));
    const markerFile = path.join(tmpDir, "should_not_exist.txt");

    try {
      // 1. Waiting on async background task -> fullyIdle is false
      const resBusy = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: JSON.stringify({
          hookEventName: "Stop",
          terminationReason: "NO_TOOL_CALL",
          fullyIdle: false,
          executionNum: 0,
        }),
        encoding: "utf8",
        env: {
          ...process.env,
          ROSFORGE_HOOK_TEST_CMD: `touch "${markerFile}"`,
        },
      });
      expect(resBusy.status).toBe(0);
      expect(JSON.parse(resBusy.stdout)).toEqual({ decision: "stop" });
      expect(fs.existsSync(markerFile)).toBe(false);

      // 2. User canceled turn -> skip tests
      const resCanceled = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: JSON.stringify({
          hookEventName: "Stop",
          terminationReason: "USER_CANCELED",
          fullyIdle: true,
          executionNum: 0,
        }),
        encoding: "utf8",
        env: {
          ...process.env,
          ROSFORGE_HOOK_TEST_CMD: `touch "${markerFile}"`,
        },
      });
      expect(resCanceled.status).toBe(0);
      expect(JSON.parse(resCanceled.stdout)).toEqual({ decision: "stop" });
      expect(fs.existsSync(markerFile)).toBe(false);

      // 3. Max retries reached -> fails open with stop so agent cannot infinite-loop
      const resMaxRetries = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: path.dirname(HOOKS_JSON_PATH),
        input: JSON.stringify({
          hookEventName: "Stop",
          terminationReason: "NO_TOOL_CALL",
          fullyIdle: true,
          executionNum: 2,
          continuationActive: true,
        }),
        encoding: "utf8",
        env: {
          ...process.env,
          ROSFORGE_HOOK_MAX_RETRIES: "2",
          ROSFORGE_HOOK_TEST_CMD: "echo still_failing && exit 1",
        },
      });
      expect(resMaxRetries.status).toBe(0);
      expect(JSON.parse(resMaxRetries.stdout)).toEqual({ decision: "stop" });
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  it("propagates real exit codes and auto-commits with fallback author identity in direct / T3 settle mode", () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "rosforge-hook-direct-"));
    const repoDir = path.join(tmpDir, "repo");
    fs.mkdirSync(repoDir, { recursive: true });

    try {
      git(repoDir, ["init"]);
      fs.writeFileSync(path.join(repoDir, "notes.txt"), "verified direct run\n");

      const passRes = spawnSync("bash", [HOOK_SCRIPT_PATH, "--direct"], {
        cwd: repoDir,
        encoding: "utf8",
        env: hookEnv({
          GIT_CONFIG_GLOBAL: "/dev/null",
          GIT_CONFIG_NOSYSTEM: "1",
          ROSFORGE_HOOK_WORKTREE: repoDir,
          ROSFORGE_HOOK_FORCE_COMMIT: "1",
          ROSFORGE_HOOK_TEST_CMD: "echo direct_ok && exit 0",
        }),
      });
      expect(passRes.status).toBe(0);
      expect(passRes.stdout).toContain("direct_ok");
      expect(git(repoDir, ["status", "--porcelain"])).toBe("");
      expect(git(repoDir, ["rev-list", "--count", "HEAD"])).toBe("1");
      expect(git(repoDir, ["log", "-1", "--format=%s"])).toBe("chore(auto): update notes.txt");

      const failRes = spawnSync("bash", [HOOK_SCRIPT_PATH], {
        cwd: REPO_ROOT,
        input: "",
        encoding: "utf8",
        env: {
          ...process.env,
          ROSFORGE_HOOK_TEST_CMD: "echo settle_fail && exit 2",
        },
      });
      expect(failRes.status).toBe(2);
      expect(failRes.stdout).toContain("settle_fail");
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });
});
