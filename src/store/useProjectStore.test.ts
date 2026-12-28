import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GeneratePreview, InterfaceDefinition, Project } from "../bindings";
import {
  defaultInterfaceTypeForKind,
  defaultParamValueForType,
  toPascalCase,
  useProjectStore,
} from "./useProjectStore";

const ipcMocks = vi.hoisted(() => ({
  openWorkspace: vi.fn(),
  createExampleProject: vi.fn(),
  getSettings: vi.fn().mockResolvedValue({ recentWorkspaces: ["/tmp/opened_ws"] }),
  validateProject: vi.fn().mockResolvedValue([]),
  saveProject: vi.fn().mockImplementation(async (p: Project) => p),
  getInterfaceCatalog: vi.fn().mockResolvedValue({
    rosDistro: "jazzy",
    source: "fallback",
    messages: ["std_msgs/msg/String", "geometry_msgs/msg/Twist"],
    services: ["std_srvs/srv/Trigger"],
    actions: ["action_tutorials_interfaces/action/Fibonacci"],
    definitions: {},
  }),
  showInterface: vi.fn(),
  previewGenerate: vi.fn(),
  applyGenerate: vi.fn(),
  syncWorkspace: vi.fn(),
  importPackages: vi.fn(),
  convertNodeToHandwritten: vi.fn(),
  addHandwrittenNode: vi.fn(),
}));

vi.mock("../bindings", () => ({
  commands: ipcMocks,
}));

function blankProject(): Project {
  return {
    schemaVersion: 1,
    name: "test_ws",
    workspacePath: "/tmp/test_ws",
    rosDistro: "jazzy",
    packages: [],
    channels: [],
    canvas: {
      positions: {},
      viewport: { x: 0, y: 0, zoom: 1 },
    },
    generatedFileHashes: {},
  };
}

describe("useProjectStore (M1–M3 graph mutations, undo/redo & IPC flows)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useProjectStore.setState({
      interfaceDefinitions: {},
      catalog: null,
      generateModalOpen: false,
      generatePreview: null,
      generating: false,
    });
    useProjectStore.getState().loadProjectDirect(blankProject());
    useProjectStore.temporal.getState().clear();
  });

  it("converts names with toPascalCase and returns defaults for params & channel kinds", () => {
    expect(toPascalCase("talker_node")).toBe("TalkerNode");
    expect(toPascalCase("123-sensor-driver")).toBe("Node123SensorDriver");
    expect(toPascalCase("   ")).toBe("RosNode");

    expect(defaultParamValueForType("bool")).toEqual({ kind: "bool", value: false });
    expect(defaultParamValueForType("int")).toEqual({ kind: "int", value: 0 });
    expect(defaultParamValueForType("double")).toEqual({ kind: "double", value: 0.0 });
    expect(defaultParamValueForType("string")).toEqual({ kind: "string", value: "" });
    expect(defaultParamValueForType("bool_array")).toEqual({ kind: "bool_array", value: [] });
    expect(defaultParamValueForType("int_array")).toEqual({ kind: "int_array", value: [] });
    expect(defaultParamValueForType("double_array")).toEqual({ kind: "double_array", value: [] });
    expect(defaultParamValueForType("string_array")).toEqual({ kind: "string_array", value: [] });

    expect(defaultInterfaceTypeForKind("topic")).toBe("std_msgs/msg/String");
    expect(defaultInterfaceTypeForKind("service")).toBe("std_srvs/srv/Trigger");
    expect(defaultInterfaceTypeForKind("action")).toBe(
      "action_tutorials_interfaces/action/Fibonacci"
    );
  });

  it("wires nodes to topic/service/action channels and deduplicates ports", () => {
    const store = useProjectStore.getState();
    const pkgId = store.addPackage("python")!;
    const nodeId = useProjectStore.getState().addNode(pkgId)!;
    const topicId = useProjectStore
      .getState()
      .addChannel("topic", { x: 400, y: 100 }, "/chatter", "std_msgs/msg/String")!;
    const srvId = useProjectStore
      .getState()
      .addChannel("service", { x: 400, y: 200 }, "/reset", "std_srvs/srv/Trigger")!;

    const portId1 = useProjectStore
      .getState()
      .connectNodeAndChannel(nodeId, topicId, "pub");
    expect(portId1).toBeTruthy();

    // Duplicate (same node, channel, kind) is ignored
    const duplicatePort = useProjectStore
      .getState()
      .connectNodeAndChannel(nodeId, topicId, "pub");
    expect(duplicatePort).toBeNull();

    // Same node can also subscribe to same topic and serve a service (with services_default QoS)
    const subPortId = useProjectStore
      .getState()
      .connectNodeAndChannel(nodeId, topicId, "sub");
    const srvPortId = useProjectStore
      .getState()
      .connectNodeAndChannel(nodeId, srvId, "srv_server");
    expect(subPortId).toBeTruthy();
    expect(srvPortId).toBeTruthy();

    const node = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(node.ports).toHaveLength(3);
    expect(node.ports.map((p) => p.kind)).toEqual(["pub", "sub", "srv_server"]);
    expect(node.ports[2].qos).toEqual({ preset: "services_default" });
  });

  it("supports undo and redo across graph edits via zundo", () => {
    const pkgId = useProjectStore.getState().addPackage("cpp")!;
    const nodeId = useProjectStore.getState().addNode(pkgId)!;
    const chId = useProjectStore.getState().addChannel("topic")!;
    useProjectStore.getState().connectNodeAndChannel(nodeId, chId, "pub");

    expect(
      useProjectStore.getState().project!.packages[0].nodes[0].ports
    ).toHaveLength(1);

    // Undo wiring
    useProjectStore.temporal.getState().undo();
    expect(
      useProjectStore.getState().project!.packages[0].nodes[0].ports
    ).toHaveLength(0);

    // Redo wiring
    useProjectStore.temporal.getState().redo();
    expect(
      useProjectStore.getState().project!.packages[0].nodes[0].ports
    ).toHaveLength(1);
  });

  it("duplicates nodes with regenerated IDs and _copy suffix, and cleans up ports on channel delete", () => {
    const pkgId = useProjectStore.getState().addPackage("python")!;
    const nodeId = useProjectStore.getState().addNode(pkgId)!;
    const chId = useProjectStore.getState().addChannel("topic")!;
    useProjectStore.getState().connectNodeAndChannel(nodeId, chId, "pub");

    useProjectStore.getState().duplicateIds([nodeId, chId]);
    const proj = useProjectStore.getState().project!;
    const nodes = proj.packages[0].nodes;
    expect(nodes).toHaveLength(2);
    expect(nodes[1].id).not.toBe(nodes[0].id);
    expect(nodes[1].name).toBe(`${nodes[0].name}_copy`);
    expect(nodes[1].ports[0].id).not.toBe(nodes[0].ports[0].id);
    expect(proj.channels).toHaveLength(2);
    expect(proj.channels[1].name).toBe(`${proj.channels[0].name}_copy`);

    // Deleting channel removes attached ports from all nodes
    useProjectStore.getState().deleteChannel(chId);
    const updatedNodes = useProjectStore.getState().project!.packages[0].nodes;
    expect(updatedNodes[0].ports).toHaveLength(0);
    expect(updatedNodes[1].ports).toHaveLength(0);
  });

  it("moves nodes across packages (updating launch entries), manages params/timers/ports, and batch-deletes IDs", () => {
    const pkg1 = useProjectStore.getState().addPackage("python")!;
    const pkg2 = useProjectStore.getState().addPackage("cpp")!;
    const node1 = useProjectStore.getState().addNode(pkg1)!;
    const node2 = useProjectStore.getState().addNode(pkg1)!;
    const ch = useProjectStore.getState().addChannel("topic")!;
    const portId = useProjectStore.getState().connectNodeAndChannel(node1, ch, "pub")!;

    // Params & timers CRUD
    useProjectStore.getState().addParam(pkg1, node1);
    useProjectStore.getState().addParam(pkg1, node1);
    let n1 = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(n1.params.map((p) => p.name)).toEqual(["param_1", "param_2"]);
    useProjectStore.getState().updateParam(pkg1, node1, n1.params[0].id, {
      name: "rate_hz",
      type: "int",
      default: { kind: "int", value: 20 },
    });
    useProjectStore.getState().deleteParam(pkg1, node1, n1.params[1].id);

    useProjectStore.getState().addTimer(pkg1, node1);
    n1 = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(n1.timers).toHaveLength(1);
    useProjectStore.getState().updateTimer(pkg1, node1, n1.timers[0].id, { periodMs: 250 });
    expect(
      useProjectStore.getState().project!.packages[0].nodes[0].timers[0].periodMs
    ).toBe(250);
    useProjectStore.getState().deleteTimer(pkg1, node1, n1.timers[0].id);
    expect(useProjectStore.getState().project!.packages[0].nodes[0].timers).toHaveLength(0);

    // Move node1 from pkg1 -> pkg2 and verify launch entries migrate cleanly
    useProjectStore
      .getState()
      .moveNodeToPackage(node1, pkg1, pkg2, { x: 40, y: 80 });
    let proj = useProjectStore.getState().project!;
    expect(proj.packages[0].nodes.map((n) => n.id)).toEqual([node2]);
    expect(proj.packages[0].launchFiles[0].entries.map((e) => e.nodeId)).toEqual([node2]);
    expect(proj.packages[1].nodes.map((n) => n.id)).toEqual([node1]);
    expect(proj.packages[1].launchFiles[0].entries.map((e) => e.nodeId)).toEqual([node1]);
    expect(proj.canvas.positions[node1]).toEqual({ x: 40, y: 80 });

    // Batch delete portId + node2, then delete pkg2
    useProjectStore.getState().deleteIds([portId, node2]);
    proj = useProjectStore.getState().project!;
    expect(proj.packages[0].nodes).toHaveLength(0);
    expect(proj.packages[1].nodes[0].ports).toHaveLength(0);

    useProjectStore.getState().deletePackage(pkg2);
    expect(useProjectStore.getState().project!.packages).toHaveLength(1);
  });

  it("attaches and undoes M3 behavior templates on ports and timers", () => {
    const pkgId = useProjectStore.getState().addPackage("python")!;
    const nodeId = useProjectStore.getState().addNode(pkgId)!;
    const chId = useProjectStore
      .getState()
      .addChannel("topic", undefined, "/count", "std_msgs/msg/Int32")!;
    const pubPortId = useProjectStore.getState().connectNodeAndChannel(nodeId, chId, "pub")!;
    const subPortId = useProjectStore.getState().connectNodeAndChannel(nodeId, chId, "sub")!;
    useProjectStore.getState().addTimer(pkgId, nodeId);

    const timerId = useProjectStore.getState().project!.packages[0].nodes[0].timers[0].id;
    useProjectStore.getState().updateTimer(pkgId, nodeId, timerId, {
      behavior: {
        template: "waveform",
        target_port_id: pubPortId,
        field: "data",
        mode: "counter",
        amplitude: 1.0,
        frequency_hz: 1.0,
        step: 1.0,
      },
    });
    useProjectStore.getState().updatePort(pkgId, nodeId, subPortId, {
      behavior: { template: "log_message", level: "info", fields: ["data"] },
    });

    const node = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(node.timers[0].behavior?.template).toBe("waveform");
    expect(node.ports.find((p) => p.id === subPortId)?.behavior?.template).toBe("log_message");

    // Undo removes the sub port behavior while keeping the timer behavior
    useProjectStore.temporal.getState().undo();
    const afterUndo = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(afterUndo.ports.find((p) => p.id === subPortId)?.behavior).toBeNull();
    expect(afterUndo.timers[0].behavior?.template).toBe("waveform");
  });

  it("executes workspace open/save, interface definition caching, and codegen preview/apply IPC flows", async () => {
    const remoteProj: Project = {
      ...blankProject(),
      name: "opened_ws",
      workspacePath: "/tmp/opened_ws",
    };
    ipcMocks.openWorkspace.mockResolvedValue(remoteProj);
    ipcMocks.createExampleProject.mockResolvedValue({
      ...remoteProj,
      name: "talker_listener_demo",
    });

    expect(await useProjectStore.getState().openWorkspace("   ")).toBe(false);
    expect(await useProjectStore.getState().openWorkspace("/tmp/opened_ws", "opened_ws")).toBe(
      true
    );
    expect(useProjectStore.getState().project?.name).toBe("opened_ws");

    expect(await useProjectStore.getState().createExampleWorkspace("/tmp/example_ws")).toBe(true);
    expect(useProjectStore.getState().project?.name).toBe("talker_listener_demo");

    // Interface definition lazy-loads once and caches subsequent calls
    const twistDef: InterfaceDefinition = {
      interfaceType: "geometry_msgs/msg/Twist",
      raw: "Vector3 linear\nVector3 angular\n",
      fields: [],
    };
    ipcMocks.showInterface.mockResolvedValue(twistDef);
    const d1 = await useProjectStore
      .getState()
      .loadInterfaceDefinition("geometry_msgs/msg/Twist");
    const d2 = await useProjectStore
      .getState()
      .loadInterfaceDefinition("geometry_msgs/msg/Twist");
    expect(d1).toEqual(twistDef);
    expect(d2).toEqual(twistDef);
    expect(ipcMocks.showInterface).toHaveBeenCalledTimes(1);

    // Generate preview & apply flow
    const fakePreview: GeneratePreview = {
      hasErrors: false,
      diagnostics: [],
      files: [
        {
          relPath: "src/py_pubsub/package.xml",
          packageId: "p1",
          nodeId: null,
          status: "created",
          content: "<package/>",
          existingContent: null,
          unifiedDiff: "+<package/>",
          nonRegionHash: "abc123",
        },
      ],
    };
    ipcMocks.previewGenerate.mockResolvedValue(fakePreview);
    await useProjectStore.getState().openGeneratePreview();
    expect(useProjectStore.getState().generateModalOpen).toBe(true);
    expect(useProjectStore.getState().generatePreview).toEqual(fakePreview);

    ipcMocks.applyGenerate.mockResolvedValue({
      project: {
        ...useProjectStore.getState().project!,
        generatedFileHashes: { "src/py_pubsub/package.xml": "abc123" },
      },
      writtenFiles: ["src/py_pubsub/package.xml"],
      skippedFiles: [],
      convertedNodeIds: [],
    });

    const genRes = await useProjectStore
      .getState()
      .applyGenerate({ "src/py_pubsub/package.xml": "overwrite" });
    expect(genRes?.writtenFiles).toEqual(["src/py_pubsub/package.xml"]);
    expect(useProjectStore.getState().generateModalOpen).toBe(false);
    expect(useProjectStore.getState().dirty).toBe(false);
  });

  it("enforces M4 read-only guards on handwritten nodes and code-origin items, and executes sync/convert/add IPC flows", async () => {
    const pkgId = useProjectStore.getState().addPackage("python")!;
    const nodeId = useProjectStore.getState().addNode(pkgId)!;
    const chId = useProjectStore
      .getState()
      .addChannel("topic", undefined, "/chatter", "std_msgs/msg/String")!;
    const ch2Id = useProjectStore
      .getState()
      .addChannel("topic", undefined, "/extra", "std_msgs/msg/String")!;

    // Seed a generated node with one `origin: "code"` port, param, and timer
    useProjectStore.getState().mutateProject((prev) => ({
      ...prev,
      packages: prev.packages.map((p) =>
        p.id === pkgId
          ? {
              ...p,
              nodes: p.nodes.map((n) =>
                n.id === nodeId
                  ? {
                      ...n,
                      ports: [
                        {
                          id: "code-port-1",
                          kind: "pub",
                          channelId: chId,
                          qos: { preset: "default" },
                          behavior: null,
                          origin: "code",
                          codeLocation: {
                            file: "src/py_pkg_1/py_pkg_1/node_1.py",
                            line: 28,
                          },
                        },
                      ],
                      params: [
                        {
                          id: "code-param-1",
                          name: "from_code",
                          type: "int",
                          default: { kind: "int", value: 10 },
                          description: "",
                          origin: "code",
                        },
                      ],
                      timers: [
                        {
                          id: "code-timer-1",
                          name: "code_tick",
                          periodMs: 200,
                          behavior: null,
                          origin: "code",
                        },
                      ],
                    }
                  : n
              ),
            }
          : p
      ),
    }));

    // Attempting to mutate or delete `origin: "code"` items on a generated node is blocked
    useProjectStore.getState().deletePort(pkgId, nodeId, "code-port-1");
    useProjectStore.getState().updatePort(pkgId, nodeId, "code-port-1", {
      qos: { preset: "sensor_data" },
    });
    useProjectStore.getState().deleteParam(pkgId, nodeId, "code-param-1");
    useProjectStore.getState().deleteTimer(pkgId, nodeId, "code-timer-1");

    const genNode = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(genNode.ports).toHaveLength(1);
    expect(genNode.ports[0].qos).toEqual({ preset: "default" });
    expect(genNode.params).toHaveLength(1);
    expect(genNode.timers).toHaveLength(1);

    // Convert node to handwritten via IPC
    const convertedProj: Project = {
      ...useProjectStore.getState().project!,
      packages: useProjectStore.getState().project!.packages.map((p) => ({
        ...p,
        nodes: p.nodes.map((n) => ({
          ...n,
          ownership: "handwritten" as const,
          sourceFile: "py_pkg_1/node_1.py",
        })),
      })),
    };
    ipcMocks.convertNodeToHandwritten.mockResolvedValue(convertedProj);
    const convertedOk = await useProjectStore
      .getState()
      .convertNodeToHandwritten(pkgId, nodeId, true);
    expect(convertedOk).toBe(true);
    expect(ipcMocks.convertNodeToHandwritten).toHaveBeenCalledWith({
      project: expect.anything(),
      packageId: pkgId,
      nodeId,
      removeRegionMarkers: true,
    });

    // Wiring, adding params, or adding timers on a handwritten node is blocked
    expect(
      useProjectStore.getState().connectNodeAndChannel(nodeId, ch2Id, "sub")
    ).toBeNull();
    useProjectStore.getState().addParam(pkgId, nodeId);
    useProjectStore.getState().addTimer(pkgId, nodeId);
    const hwNode = useProjectStore.getState().project!.packages[0].nodes[0];
    expect(hwNode.ports).toHaveLength(1);
    expect(hwNode.params).toHaveLength(1);
    expect(hwNode.timers).toHaveLength(1);

    // Add handwritten node & manual syncWorkspaceNow IPC flows
    const addedNodeProj: Project = {
      ...useProjectStore.getState().project!,
      packages: useProjectStore.getState().project!.packages.map((p) => ({
        ...p,
        nodes: [
          ...p.nodes,
          {
            id: "hw-node-2",
            name: "imported_monitor",
            executable: "imported_monitor",
            className: "ImportedMonitor",
            namespace: "",
            ownership: "handwritten" as const,
            ports: [],
            params: [],
            timers: [],
            sourceFile: "py_pkg_1/imported_monitor.py",
          },
        ],
      })),
    };
    ipcMocks.addHandwrittenNode.mockResolvedValue(addedNodeProj);
    expect(
      await useProjectStore
        .getState()
        .addHandwrittenNode(pkgId, "py_pkg_1/imported_monitor.py")
    ).toBe(true);
    expect(useProjectStore.getState().selected).toEqual({
      kind: "node",
      id: "hw-node-2",
      packageId: pkgId,
    });

    ipcMocks.syncWorkspace.mockResolvedValue({
      project: addedNodeProj,
      syncedFiles: ["src/py_pkg_1/py_pkg_1/imported_monitor.py"],
      createdChannels: 0,
      updatedNodes: 1,
    });
    expect(await useProjectStore.getState().syncWorkspaceNow()).toBe(true);
  });

  it("imports existing packages, logs the report, and surfaces warnings/skips (M5)", async () => {
    const imported = { ...blankProject(), packages: [] };
    ipcMocks.importPackages.mockResolvedValueOnce({
      project: imported,
      report: {
        scannedPath: "/tmp/test_ws",
        discoveredPackages: ["kutra_description"],
        discoveredNodes: ["rviz2::rviz2"],
        discoveredChannels: ["/tf (tf2_msgs/msg/TFMessage)"],
        discoveredLaunchFiles: ["kutra_description/launch/display.launch.py"],
        warnings: ["legacy.launch.xml not parsed"],
        skipped: ["Package 'x' already exists in project"],
      },
    });
    expect(await useProjectStore.getState().importPackages()).toBe(true);
    expect(ipcMocks.importPackages).toHaveBeenCalledWith(expect.objectContaining({ name: "test_ws" }), null);
    const log = useProjectStore.getState().outputLog.map((l) => `${l.level}:${l.text}`);
    expect(log.some((l) => l.startsWith("info:Imported 1 package(s), 1 node(s), 1 channel(s), 1 launch file(s)"))).toBe(true);
    expect(log).toContain("warn:legacy.launch.xml not parsed");
    expect(log).toContain("warn:Skipped: Package 'x' already exists in project");

    ipcMocks.importPackages.mockRejectedValueOnce("Scan directory does not exist");
    expect(await useProjectStore.getState().importPackages("nope")).toBe(false);
    expect(useProjectStore.getState().syncing).toBe(false);
    expect(useProjectStore.getState().outputLog.at(-1)?.level).toBe("error");
  });
});
