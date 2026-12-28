import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  BuildFinishedEvent,
  BuildOutputEvent,
  Package,
  Project,
  RosNode,
  RunExitedEvent,
  RunOutputEvent,
  RunRequest,
} from "../bindings";
import { DEFAULT_SETTINGS, useAppStore } from "./useAppStore";
import { useProjectStore } from "./useProjectStore";
import { resolveNodeSourcePath, useRunnerStore } from "./useRunnerStore";

const eventBus = vi.hoisted(() => {
  const handlers = new Map<string, Set<(event: { payload: unknown }) => void>>();
  return {
    handlers,
    listenMock: vi.fn(
      async (eventName: string, cb: (event: { payload: unknown }) => void) => {
        if (!handlers.has(eventName)) {
          handlers.set(eventName, new Set());
        }
        handlers.get(eventName)!.add(cb);
        return () => {
          handlers.get(eventName)?.delete(cb);
        };
      }
    ),
    emit(eventName: string, payload: unknown) {
      for (const cb of handlers.get(eventName) ?? []) {
        cb({ payload });
      }
    },
    reset() {
      handlers.clear();
      this.listenMock.mockClear();
    },
  };
});

const ipcMocks = vi.hoisted(() => ({
  validateProject: vi.fn().mockResolvedValue([]),
  saveProject: vi.fn().mockImplementation(async (p: Project) => p),
  startBuild: vi.fn(),
  cancelBuild: vi.fn(),
  cleanWorkspace: vi.fn(),
  startRun: vi.fn(),
  stopRun: vi.fn(),
  openInEditor: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: eventBus.listenMock,
}));

vi.mock("../bindings", () => ({
  commands: ipcMocks,
}));

function makeSampleProject(): { project: Project; pkg: Package; node: RosNode } {
  const node: RosNode = {
    id: "node-talker",
    name: "talker",
    executable: "talker_exec",
    className: "TalkerNode",
    namespace: "",
    ownership: "generated",
    ports: [],
    params: [],
    timers: [],
    sourceFile: null,
  };
  const pkg: Package = {
    id: "pkg-py",
    name: "py_pubsub",
    lang: "python",
    version: "0.1.0",
    description: "Test pkg",
    maintainer: { name: "Dev", email: "dev@example.com" },
    license: "Apache-2.0",
    nodes: [node],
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
  };
  const project: Project = {
    schemaVersion: 1,
    name: "demo_ws",
    workspacePath: "/tmp/demo_ws",
    rosDistro: "jazzy",
    packages: [pkg],
    channels: [],
    canvas: {
      positions: {},
      viewport: { x: 0, y: 0, zoom: 1 },
    },
    generatedFileHashes: {},
  };
  return { project, pkg, node };
}

describe("useRunnerStore (M2 build, run, streaming events & buildBeforeRun policy)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    eventBus.reset();
    useAppStore.setState({
      settings: { ...DEFAULT_SETTINGS, buildBeforeRun: true },
    });
    const { project } = makeSampleProject();
    useProjectStore.setState({
      project,
      dirty: false,
      diagnostics: [],
      outputLog: [],
      bottomTab: "problems",
      bottomPanelOpen: false,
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
  });

  it("streams build output, switches to Problems tab on diagnostic failure, and prevents concurrent builds", async () => {
    const cleanup = await useRunnerStore.getState().initListeners();
    expect(eventBus.listenMock).toHaveBeenCalledTimes(5);

    // A second caller (React StrictMode re-mount) shares the listeners instead of registering again
    const cleanup2 = await useRunnerStore.getState().initListeners();
    expect(eventBus.listenMock).toHaveBeenCalledTimes(5);

    // Verify M4 `rosforge:project-synced` event updates active project and openCodeLocation resolves workspace path
    const beforeProj = useProjectStore.getState().project!;
    eventBus.emit("rosforge:project-synced", {
      project: {
        ...beforeProj,
        channels: [
          ...beforeProj.channels,
          {
            id: "ch-synced",
            kind: "topic",
            name: "/synced_topic",
            type: "std_msgs/msg/String",
          },
        ],
      },
      changedFiles: ["src/py_pubsub/py_pubsub/talker.py"],
      summary: "Synced 1 file(s) from disk.",
    });
    expect(
      useProjectStore
        .getState()
        .project?.channels.some((c) => c.name === "/synced_topic")
    ).toBe(true);

    await useRunnerStore.getState().openCodeLocation({
      file: "src/py_pubsub/py_pubsub/talker.py",
      line: 37,
    });
    expect(ipcMocks.openInEditor).toHaveBeenCalledWith(
      "/tmp/demo_ws/src/py_pubsub/py_pubsub/talker.py",
      37
    );

    ipcMocks.startBuild.mockResolvedValue({
      buildId: "build-1",
      command: "colcon build --symlink-install --packages-select 'py_pubsub'",
    });

    const started = await useRunnerStore.getState().buildProject("project");
    expect(started).toBe(true);
    expect(useRunnerStore.getState().building).toBe(true);
    expect(useProjectStore.getState().bottomTab).toBe("build");
    expect(useProjectStore.getState().bottomPanelOpen).toBe(true);

    // Concurrent build is rejected while building
    const secondTry = await useRunnerStore.getState().buildProject("all");
    expect(secondTry).toBe(false);
    expect(ipcMocks.startBuild).toHaveBeenCalledTimes(1);

    // Stream stdout & stderr for active build (and ignore foreign buildId)
    eventBus.emit("rosforge:build-output", {
      buildId: "other-build",
      stream: "stdout",
      line: "ignored line",
    } satisfies BuildOutputEvent);
    eventBus.emit("rosforge:build-output", {
      buildId: "build-1",
      stream: "stdout",
      line: "Starting >>> py_pubsub",
    } satisfies BuildOutputEvent);
    eventBus.emit("rosforge:build-output", {
      buildId: "build-1",
      stream: "stderr",
      line: "SyntaxError: invalid syntax",
    } satisfies BuildOutputEvent);

    expect(
      useRunnerStore.getState().buildLines.some((l) => l.line.includes("Starting >>> py_pubsub"))
    ).toBe(true);
    expect(
      useRunnerStore.getState().buildLines.some((l) => l.line === "ignored line")
    ).toBe(false);

    // Emit failed build with diagnostic -> auto-switches bottom tab to "problems"
    eventBus.emit("rosforge:build-finished", {
      buildId: "build-1",
      success: false,
      cancelled: false,
      exitCode: 1,
      durationMs: 1250,
      diagnostics: [
        {
          severity: "error",
          message: "Python: SyntaxError: invalid syntax",
          file: "/tmp/demo_ws/src/py_pubsub/py_pubsub/talker.py",
          line: 14,
        },
      ],
    } satisfies BuildFinishedEvent);

    const st = useRunnerStore.getState();
    expect(st.building).toBe(false);
    expect(st.lastBuild?.success).toBe(false);
    expect(st.buildDiagnostics).toHaveLength(1);
    expect(useProjectStore.getState().bottomTab).toBe("problems");

    // The first caller releasing must not tear down listeners the second still uses
    cleanup();
    expect(useRunnerStore.getState().initialized).toBe(true);
    cleanup2();
    expect(useRunnerStore.getState().initialized).toBe(false);
  });

  it("queues run behind build when buildBeforeRun is enabled, then auto-starts run on build success", async () => {
    await useRunnerStore.getState().initListeners();

    ipcMocks.startBuild.mockResolvedValue({
      buildId: "build-42",
      command: "colcon build --symlink-install --packages-select 'py_pubsub'",
    });
    ipcMocks.startRun.mockResolvedValue({
      runId: "run-1",
      label: "Project: demo_ws",
      command: "ros2 launch '/tmp/demo_ws/.rosforge/run_all.launch.py'",
      nodeIds: ["node-talker"],
    });

    const ok = await useRunnerStore.getState().runWholeProject();
    expect(ok).toBe(true);
    expect(ipcMocks.startBuild).toHaveBeenCalledTimes(1);
    expect(ipcMocks.startRun).not.toHaveBeenCalled();
    expect(useRunnerStore.getState().pendingRunAfterBuild?.target.kind).toBe("whole_project");

    // Attempting another run while build is active is blocked (F2.6)
    const { pkg, node } = makeSampleProject();
    const blocked = await useRunnerStore.getState().runSingleNode(pkg, node);
    expect(blocked).toBe(false);

    // Finish build with success -> queued run starts automatically!
    eventBus.emit("rosforge:build-finished", {
      buildId: "build-42",
      success: true,
      cancelled: false,
      exitCode: 0,
      durationMs: 800,
      diagnostics: [],
    } satisfies BuildFinishedEvent);

    // Allow microtask for startRunDirect promise
    await Promise.resolve();
    await Promise.resolve();

    expect(ipcMocks.startRun).toHaveBeenCalledTimes(1);
    expect(useRunnerStore.getState().runs).toHaveLength(1);
    expect(useRunnerStore.getState().activeRunId).toBe("run-1");
    expect(useProjectStore.getState().bottomTab).toBe("run");
  });

  it("streams run logs with nodePrefix/level, handles exit/stop/close, and supports skipBuild", async () => {
    await useRunnerStore.getState().initListeners();
    useAppStore.setState({
      settings: { ...DEFAULT_SETTINGS, buildBeforeRun: false },
    });

    const { pkg, node } = makeSampleProject();
    ipcMocks.startRun
      .mockResolvedValueOnce({
        runId: "run-pkg",
        label: "py_pubsub (py_pubsub.launch.py)",
        command: "ros2 launch 'py_pubsub' 'py_pubsub.launch.py'",
        nodeIds: ["node-talker"],
      })
      .mockResolvedValueOnce({
        runId: "run-node",
        label: "py_pubsub/talker",
        command: "ros2 run 'py_pubsub' 'talker_exec'",
        nodeIds: ["node-talker"],
      });
    ipcMocks.stopRun.mockResolvedValue(true);

    await useRunnerStore.getState().runPackageLaunch(pkg);
    await useRunnerStore.getState().runSingleNode(pkg, node);
    expect(ipcMocks.startBuild).not.toHaveBeenCalled();
    expect(useRunnerStore.getState().runs).toHaveLength(2);
    expect(useRunnerStore.getState().activeRunId).toBe("run-node");

    eventBus.emit("rosforge:run-output", {
      runId: "run-pkg",
      stream: "stdout",
      line: "[talker-1] [INFO] publishing hello",
      nodePrefix: "talker-1",
      level: "INFO",
    } satisfies RunOutputEvent);

    const pkgSession = useRunnerStore
      .getState()
      .runs.find((r) => r.runId === "run-pkg")!;
    expect(pkgSession.lines).toHaveLength(2); // initial `$ command` + output line
    expect(pkgSession.lines[1].nodePrefix).toBe("talker-1");
    expect(pkgSession.lines[1].level).toBe("INFO");

    // Non-zero exit marks run as failed
    eventBus.emit("rosforge:run-exited", {
      runId: "run-pkg",
      stopped: false,
      exitCode: 2,
    } satisfies RunExitedEvent);
    expect(
      useRunnerStore.getState().runs.find((r) => r.runId === "run-pkg")?.status
    ).toBe("failed");

    // Closing an active running tab sends stopRun and switches activeRunId to remaining tab
    useRunnerStore.getState().closeRunTab("run-node");
    expect(ipcMocks.stopRun).toHaveBeenCalledWith("run-node");
    expect(useRunnerStore.getState().runs).toHaveLength(1);
    expect(useRunnerStore.getState().activeRunId).toBe("run-pkg");

    // Clear logs on remaining tab
    useRunnerStore.getState().clearRunLogs("run-pkg");
    expect(useRunnerStore.getState().runs[0].lines).toHaveLength(0);
  });

  it("handles cancelBuild, cleanWorkspace, restartRun, and openNodeSource", async () => {
    const { pkg, node } = makeSampleProject();
    ipcMocks.cancelBuild.mockResolvedValue(true);
    ipcMocks.cleanWorkspace.mockResolvedValue({
      removedPaths: ["/tmp/demo_ws/build/py_pubsub", "/tmp/demo_ws/log"],
    });
    ipcMocks.openInEditor.mockResolvedValue(undefined);
    ipcMocks.startRun.mockResolvedValue({
      runId: "run-restarted",
      label: "py_pubsub/talker",
      command: "ros2 run 'py_pubsub' 'talker_exec'",
      nodeIds: ["node-talker"],
    });

    const req: RunRequest = {
      workspacePath: "/tmp/demo_ws",
      label: "py_pubsub/talker",
      target: {
        kind: "single_node",
        packageName: "py_pubsub",
        executable: "talker_exec",
        nodeId: "node-talker",
        nodeName: "talker",
      },
    };
    useRunnerStore.setState({
      pendingRunAfterBuild: req,
      runs: [
        {
          runId: "run-old",
          label: req.label,
          command: "ros2 run 'py_pubsub' 'talker_exec'",
          request: req,
          nodeIds: ["node-talker"],
          status: "exited",
          exitCode: 0,
          lines: [],
          startedAt: Date.now(),
        },
      ],
      activeRunId: "run-old",
    });

    await useRunnerStore.getState().cancelBuild();
    expect(ipcMocks.cancelBuild).toHaveBeenCalledTimes(1);
    expect(useRunnerStore.getState().pendingRunAfterBuild).toBeNull();

    await useRunnerStore.getState().cleanWorkspace(false);
    expect(ipcMocks.cleanWorkspace).toHaveBeenCalledWith({
      workspacePath: "/tmp/demo_ws",
      packages: ["py_pubsub"],
      cleanAll: false,
    });

    await useRunnerStore.getState().restartRun("run-old");
    expect(useRunnerStore.getState().runs.map((r) => r.runId)).toEqual(["run-restarted"]);

    await useRunnerStore.getState().openNodeSource(pkg, node);
    expect(ipcMocks.openInEditor).toHaveBeenCalledWith(
      "/tmp/demo_ws/src/py_pubsub/py_pubsub/talker.py",
      1
    );

    // Windows drive-letter sourceFile override is preserved verbatim
    expect(
      resolveNodeSourcePath("/tmp/demo_ws", pkg, {
        ...node,
        sourceFile: "E:\\Dev\\ws\\custom.py",
      })
    ).toBe("E:\\Dev\\ws\\custom.py");
  });

  it("runs launch-only external nodes of imported packages from their own ROS package (M5)", async () => {
    useAppStore.setState({ settings: { ...DEFAULT_SETTINGS, buildBeforeRun: false } });
    const { project, pkg, node } = makeSampleProject();
    useProjectStore.setState({
      project: {
        ...project,
        importedPackages: {
          [pkg.id]: { relDir: "kutra_description", externalNodePackages: { [node.id]: "rviz2" } },
        },
      },
    });
    ipcMocks.startRun.mockResolvedValue({ runId: "r", label: "x", command: "ros2 run rviz2 talker_exec", nodeIds: [node.id] });
    await useRunnerStore.getState().runSingleNode(pkg, node);
    expect(ipcMocks.startRun.mock.calls[0][0].target).toMatchObject({ kind: "single_node", packageName: "rviz2" });
  });
});
