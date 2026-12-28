import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  BuildFinishedEvent,
  BuildOutputEvent,
  Project,
  RunExitedEvent,
  RunOutputEvent,
} from "../bindings";
import App from "../App";
import { DEFAULT_SETTINGS, useAppStore } from "../store/useAppStore";
import { useProjectStore } from "../store/useProjectStore";
import { useRunnerStore } from "../store/useRunnerStore";

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const eventBus = vi.hoisted(() => {
  const handlers = new Map<string, (ev: { payload: unknown }) => void>();
  return {
    handlers,
    listenMock: vi.fn(
      async (name: string, cb: (ev: { payload: unknown }) => void) => {
        handlers.set(name, cb);
        return () => {
          handlers.delete(name);
        };
      }
    ),
    emit(name: string, payload: unknown) {
      handlers.get(name)?.({ payload });
    },
  };
});

const ipcMocks = vi.hoisted(() => ({
  ping: vi.fn().mockResolvedValue({
    ok: true,
    reply: "pong",
    appVersion: "0.1.0",
    platform: "linux",
  }),
  getSettings: vi.fn().mockResolvedValue({
    rosSetupPath: "/opt/ros/jazzy/setup.bash",
    defaultWorkspace: "/tmp/app_ws",
    defaultMaintainerName: "Dev",
    defaultMaintainerEmail: "dev@rosforge.local",
    rosDomainId: 0,
    externalEditorCommand: "code -g {file}:{line}",
    theme: "dark",
    buildBeforeRun: true,
    wslDistro: "",
    recentWorkspaces: [],
  }),
  saveSettings: vi.fn().mockImplementation(async (s) => s),
  checkRosHealth: vi.fn().mockResolvedValue({
    available: true,
    rosSetupPath: "/opt/ros/jazzy/setup.bash",
    rosDomainId: 0,
    rosDistro: "jazzy",
    message: "ROS 2 Jazzy ready",
    detail: null,
  }),
  getInterfaceCatalog: vi.fn().mockResolvedValue({
    rosDistro: "jazzy",
    source: "fallback",
    messages: ["std_msgs/msg/String"],
    services: [],
    actions: [],
    definitions: {},
  }),
  validateProject: vi.fn().mockResolvedValue([]),
  saveProject: vi.fn().mockImplementation(async (p: Project) => p),
  startBuild: vi.fn(),
  cancelBuild: vi.fn().mockResolvedValue(true),
  cleanWorkspace: vi.fn().mockResolvedValue({ removedPaths: ["/tmp/app_ws/build"] }),
  startRun: vi.fn(),
  stopRun: vi.fn().mockResolvedValue(true),
  openInEditor: vi.fn().mockResolvedValue(null),
  syncWorkspace: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: eventBus.listenMock,
}));

vi.mock("../bindings", () => ({
  commands: ipcMocks,
}));

function makeAppProject(): Project {
  return {
    schemaVersion: 1,
    name: "build_run_ui_ws",
    workspacePath: "/tmp/app_ws",
    rosDistro: "jazzy",
    channels: [
      {
        id: "ch-1",
        kind: "topic",
        name: "/chatter",
        type: "std_msgs/msg/String",
      },
    ],
    packages: [
      {
        id: "pkg-py",
        name: "py_pubsub",
        lang: "python",
        version: "0.1.0",
        description: "",
        maintainer: { name: "Dev", email: "dev@rosforge.local" },
        license: "Apache-2.0",
        nodes: [
          {
            id: "node-talker",
            name: "talker",
            executable: "talker",
            className: "TalkerNode",
            namespace: "",
            ownership: "generated",
            ports: [
              {
                id: "pt-1",
                kind: "pub",
                channelId: "ch-1",
                qos: { preset: "default" },
                behavior: null,
                origin: "ui",
                codeLocation: null,
              },
            ],
            params: [],
            timers: [],
            sourceFile: null,
          },
        ],
        launchFiles: [
          {
            id: "lf-1",
            name: "py_pubsub.launch.py",
            entries: [
              {
                nodeId: "node-talker",
                nameOverride: null,
                namespace: null,
                remaps: [],
                paramOverrides: {},
              },
            ],
          },
        ],
        extraDeps: [],
      },
    ],
    canvas: {
      positions: {
        "pkg-py": { x: 40, y: 60 },
        "node-talker": { x: 24, y: 56 },
        "ch-1": { x: 420, y: 100 },
      },
      viewport: { x: 0, y: 0, zoom: 1 },
    },
    generatedFileHashes: {},
  };
}

let container: HTMLDivElement | null = null;
let root: Root | null = null;

// Polyfill ResizeObserver for ReactFlow inside jsdom
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
(globalThis as Record<string, unknown>).ResizeObserver = ResizeObserverStub;

describe("End-to-End Frontend Build & Run UI Flow (Toolbar + BottomPanel)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    eventBus.handlers.clear();
    useAppStore.setState({
      settings: { ...DEFAULT_SETTINGS, buildBeforeRun: true },
      rosHealth: {
        available: true,
        rosSetupPath: "/opt/ros/jazzy/setup.bash",
        rosDomainId: 0,
        rosDistro: "jazzy",
        message: "ok",
        detail: null,
      },
    });
    useRunnerStore.setState({
      initialized: false,
      building: false,
      activeBuildId: null,
      buildCommand: null,
      buildLines: [],
      buildDiagnostics: [],
      lastBuild: null,
      runs: [],
      activeRunId: null,
      pendingRunAfterBuild: null,
    });
    useProjectStore.setState({
      project: makeAppProject(),
      dirty: false,
      diagnostics: [],
      bottomTab: "problems",
      bottomPanelOpen: true,
      outputLog: [],
    });
  });

  afterEach(async () => {
    if (root) {
      await act(async () => {
        root!.unmount();
      });
      root = null;
    }
    if (container) {
      container.remove();
      container = null;
    }
  });

  it("drives Build -> ANSI streaming -> Cancel, then Run (buildBeforeRun) -> live Run logs -> Stop", async () => {
    container = document.createElement("div");
    document.body.appendChild(container);
    root = createRoot(container);

    await act(async () => {
      root!.render(<App />);
    });

    // 1. Click top-bar Build button -> starts colcon build and switches BottomPanel to Build tab
    ipcMocks.startBuild.mockResolvedValueOnce({
      buildId: "b-100",
      command: "colcon build --symlink-install --packages-select 'py_pubsub'",
    });

    const findToolbarBtn = (label: string) =>
      Array.from(container!.querySelectorAll("header button")).find((b) =>
        b.textContent?.trim() === label
      ) as HTMLButtonElement | undefined;

    const buildBtn = findToolbarBtn("Build")!;
    expect(buildBtn).toBeTruthy();
    expect(buildBtn.disabled).toBe(false);

    await act(async () => {
      buildBtn.click();
    });

    expect(ipcMocks.startBuild).toHaveBeenCalledWith({
      workspacePath: "/tmp/app_ws",
      mode: "project",
      packages: ["py_pubsub"],
    });
    expect(useProjectStore.getState().bottomTab).toBe("build");

    // While building, Run button is disabled (F2.6) and Build button shows "Cancel"
    const runBtnDuringBuild = Array.from(
      container.querySelectorAll("header button")
    ).find((b) => b.textContent?.includes("Run")) as HTMLButtonElement;
    expect(runBtnDuringBuild.disabled).toBe(true);

    // Stream ANSI build output and verify rendered console text
    await act(async () => {
      eventBus.emit("rosforge:build-output", {
        buildId: "b-100",
        stream: "stdout",
        line: "\x1b[32mStarting >>> py_pubsub\x1b[0m",
      } satisfies BuildOutputEvent);
    });
    expect(container.textContent).toContain("Starting >>> py_pubsub");

    // Click Cancel on toolbar while build is active
    const cancelBtn = findToolbarBtn("Cancel")!;
    expect(cancelBtn).toBeTruthy();
    await act(async () => {
      cancelBtn.click();
    });
    expect(ipcMocks.cancelBuild).toHaveBeenCalledTimes(1);

    await act(async () => {
      eventBus.emit("rosforge:build-finished", {
        buildId: "b-100",
        success: false,
        cancelled: true,
        exitCode: null,
        durationMs: 420,
        diagnostics: [],
      } satisfies BuildFinishedEvent);
    });

    // 2. Click Run on toolbar -> queues behind buildBeforeRun, then auto-launches Run tab on build success
    ipcMocks.startBuild.mockResolvedValueOnce({
      buildId: "b-101",
      command: "colcon build --symlink-install --packages-select 'py_pubsub'",
    });
    ipcMocks.startRun.mockResolvedValueOnce({
      runId: "r-200",
      label: "Project: build_run_ui_ws",
      command: "ros2 launch '/tmp/app_ws/.rosforge/run_all.launch.py'",
      nodeIds: ["node-talker"],
    });

    const runBtn = findToolbarBtn("Run")!;
    expect(runBtn.disabled).toBe(false);
    await act(async () => {
      runBtn.click();
    });
    expect(ipcMocks.startBuild).toHaveBeenCalledTimes(2);
    expect(ipcMocks.startRun).not.toHaveBeenCalled();

    // Finish queued build -> Run starts automatically!
    await act(async () => {
      eventBus.emit("rosforge:build-finished", {
        buildId: "b-101",
        success: true,
        cancelled: false,
        exitCode: 0,
        durationMs: 1200,
        diagnostics: [],
      } satisfies BuildFinishedEvent);
    });

    expect(ipcMocks.startRun).toHaveBeenCalledWith({
      workspacePath: "/tmp/app_ws",
      label: "Project: build_run_ui_ws",
      target: {
        kind: "whole_project",
        packages: [
          {
            packageName: "py_pubsub",
            launchFile: "py_pubsub.launch.py",
          },
        ],
        nodeIds: ["node-talker"],
      },
    });
    expect(useProjectStore.getState().bottomTab).toBe("run");

    // Stream live ROS 2 node output into Run tab
    await act(async () => {
      eventBus.emit("rosforge:run-output", {
        runId: "r-200",
        stream: "stdout",
        line: "[talker-1] [INFO] [1798.1] [talker]: Publishing UI test message",
        nodePrefix: "talker-1",
        level: "INFO",
      } satisfies RunOutputEvent);
    });
    expect(container.textContent).toContain("Publishing UI test message");

    // Click Stop button in BottomPanel Run toolbar
    const stopBtn = Array.from(container.querySelectorAll("button")).find(
      (b) => b.title === "Stop process (SIGINT)" || b.textContent?.trim() === "Stop"
    )!;
    expect(stopBtn).toBeTruthy();
    await act(async () => {
      stopBtn.click();
    });
    expect(ipcMocks.stopRun).toHaveBeenCalledWith("r-200");

    await act(async () => {
      eventBus.emit("rosforge:run-exited", {
        runId: "r-200",
        stopped: true,
        exitCode: 0,
      } satisfies RunExitedEvent);
    });
    expect(container.textContent).toContain("Process stopped (SIGINT).");
  });
});
