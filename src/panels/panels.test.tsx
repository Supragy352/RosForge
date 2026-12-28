import { ReactFlowProvider } from "@xyflow/react";
import React, { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  Behavior,
  GeneratePreview,
  Package,
  Project,
  RosChannel,
  RosNode,
} from "../bindings";
import { DEFAULT_SETTINGS, useAppStore } from "../store/useAppStore";
import { RosNodeCard } from "../canvas/RosNodeCard";
import { useProjectStore } from "../store/useProjectStore";
import { useRunnerStore } from "../store/useRunnerStore";
import { BehaviorEditor } from "./BehaviorEditor";
import { BottomPanel } from "./BottomPanel";
import { GeneratePreviewModal } from "./GeneratePreviewModal";
import { Inspector } from "./Inspector";

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const ipcMocks = vi.hoisted(() => ({
  validateProject: vi.fn().mockResolvedValue([]),
  saveProject: vi.fn().mockImplementation(async (p: Project) => p),
  showInterface: vi.fn(),
  applyGenerate: vi.fn(),
  openInEditor: vi.fn().mockResolvedValue(undefined),
  stopRun: vi.fn().mockResolvedValue(true),
  cancelBuild: vi.fn().mockResolvedValue(true),
  convertNodeToHandwritten: vi.fn(),
  addHandwrittenNode: vi.fn(),
  listPackageSourceCandidates: vi
    .fn()
    .mockResolvedValue({ packageId: "pkg-1", files: ["py_ctrl/extra_hw.py"] }),
  syncWorkspace: vi.fn(),
}));

vi.mock("../bindings", () => ({
  commands: ipcMocks,
}));

let container: HTMLDivElement | null = null;
let root: Root | null = null;

async function render(ui: React.ReactElement) {
  if (!container) {
    container = document.createElement("div");
    document.body.appendChild(container);
    root = createRoot(container);
  }
  await act(async () => {
    root!.render(ui);
  });
  return container;
}

async function setControlValue(
  el: HTMLInputElement | HTMLSelectElement,
  value: string
) {
  const proto =
    el instanceof HTMLSelectElement
      ? HTMLSelectElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  await act(async () => {
    setter?.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

async function clickElement(el: HTMLElement) {
  await act(async () => {
    el.click();
  });
}

function makeFixture(): {
  project: Project;
  pkg: Package;
  node: RosNode;
  inChannel: RosChannel;
  outChannel: RosChannel;
} {
  const inChannel: RosChannel = {
    id: "ch-twist",
    kind: "topic",
    name: "/cmd_vel",
    type: "geometry_msgs/msg/Twist",
  };
  const outChannel: RosChannel = {
    id: "ch-speed",
    kind: "topic",
    name: "/speed",
    type: "std_msgs/msg/Float64",
  };
  const node: RosNode = {
    id: "node-1",
    name: "controller",
    executable: "controller",
    className: "ControllerNode",
    namespace: "",
    ownership: "generated",
    ports: [
      {
        id: "pt-pub",
        kind: "pub",
        channelId: "ch-speed",
        qos: { preset: "default" },
        behavior: null,
        origin: "ui",
        codeLocation: null,
      },
      {
        id: "pt-sub",
        kind: "sub",
        channelId: "ch-twist",
        qos: { preset: "default" },
        behavior: null,
        origin: "ui",
        codeLocation: null,
      },
    ],
    params: [],
    timers: [],
    sourceFile: null,
  };
  const pkg: Package = {
    id: "pkg-1",
    name: "py_ctrl",
    lang: "python",
    version: "0.1.0",
    description: "",
    maintainer: { name: "Dev", email: "dev@example.com" },
    license: "Apache-2.0",
    nodes: [node],
    launchFiles: [],
    extraDeps: [],
  };
  const project: Project = {
    schemaVersion: 1,
    name: "ui_ws",
    workspacePath: "/tmp/ui_ws",
    rosDistro: "jazzy",
    packages: [pkg],
    channels: [inChannel, outChannel],
    canvas: {
      positions: {},
      viewport: { x: 0, y: 0, zoom: 1 },
    },
    generatedFileHashes: {},
  };
  return { project, pkg, node, inChannel, outChannel };
}

describe("React Panel Integration Tests (BehaviorEditor, BottomPanel, GeneratePreviewModal)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({ settings: DEFAULT_SETTINGS });
    const { project } = makeFixture();
    useProjectStore.setState({
      project,
      dirty: false,
      diagnostics: [],
      selected: null,
      focusTargetId: null,
      bottomTab: "problems",
      bottomPanelOpen: true,
      outputLog: [],
      generateModalOpen: false,
      generatePreview: null,
      generating: false,
      interfaceDefinitions: {
        "geometry_msgs/msg/Twist": {
          interfaceType: "geometry_msgs/msg/Twist",
          raw: "Vector3 linear\n\tfloat64 x\nVector3 angular\n\tfloat64 z\n",
          fields: [
            {
              name: "linear",
              fieldType: "geometry_msgs/Vector3",
              children: [{ name: "x", fieldType: "float64", children: [] }],
            },
            {
              name: "angular",
              fieldType: "geometry_msgs/Vector3",
              children: [{ name: "z", fieldType: "float64", children: [] }],
            },
          ],
        },
        "std_msgs/msg/Float64": {
          interfaceType: "std_msgs/msg/Float64",
          raw: "float64 data\n",
          fields: [{ name: "data", fieldType: "float64", children: [] }],
        },
      },
    });
    useRunnerStore.setState({
      building: false,
      buildLines: [],
      buildDiagnostics: [],
      lastBuild: null,
      runs: [],
      activeRunId: null,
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

  it("BehaviorEditor disables templates on handwritten nodes and edits catalog field chips on generated nodes", async () => {
    const { node, inChannel, outChannel } = makeFixture();
    const channelsById = new Map<string, RosChannel>([
      [inChannel.id, inChannel],
      [outChannel.id, outChannel],
    ]);
    const onChange = vi.fn<(next: Behavior | null) => void>();

    // 1. Handwritten node shows informational banner only
    const domHw = await render(
      <BehaviorEditor
        hostKind="sub"
        node={{ ...node, ownership: "handwritten" }}
        hostChannel={inChannel}
        channelsById={channelsById}
        behavior={null}
        onChange={onChange}
      />
    );
    expect(domHw.textContent).toContain(
      "Behavior templates are only available on generated nodes."
    );
    expect(domHw.querySelector("select")).toBeNull();

    // 2. Generated node selects Log Message template
    const domGen = await render(
      <BehaviorEditor
        hostKind="sub"
        node={node}
        hostChannel={inChannel}
        channelsById={channelsById}
        behavior={null}
        onChange={onChange}
      />
    );
    const templateSelect = domGen.querySelector("select") as HTMLSelectElement;
    expect(templateSelect).toBeTruthy();
    await setControlValue(templateSelect, "log_message");
    expect(onChange).toHaveBeenCalledWith({
      template: "log_message",
      level: "info",
      fields: [],
    });

    // 3. Re-render with active log_message behavior -> field chips from Twist definition appear
    onChange.mockClear();
    await render(
      <BehaviorEditor
        hostKind="sub"
        node={node}
        hostChannel={inChannel}
        channelsById={channelsById}
        behavior={{ template: "log_message", level: "info", fields: [] }}
        onChange={onChange}
      />
    );
    const chipBtn = Array.from(domGen.querySelectorAll("button")).find(
      (b) => b.textContent === "linear.x"
    )!;
    expect(chipBtn).toBeTruthy();
    await clickElement(chipBtn);
    expect(onChange).toHaveBeenCalledWith({
      template: "log_message",
      level: "info",
      fields: ["linear.x"],
    });
  });

  it("BottomPanel routes diagnostic clicks to canvas selection or external editor and filters Run logs", async () => {
    useProjectStore.setState({
      diagnostics: [
        {
          severity: "warning",
          message: "Topic '/cmd_vel' has subscriber(s) but no publisher.",
          targetId: "node-1",
        },
      ],
    });
    useRunnerStore.setState({
      buildDiagnostics: [
        {
          severity: "error",
          message: "expected ';' before '}' token",
          file: "/tmp/ui_ws/src/cpp_pkg/src/node.cpp",
          line: 42,
        },
      ],
      runs: [
        {
          runId: "run-1",
          label: "Project: ui_ws",
          command: "ros2 launch all",
          request: {
            workspacePath: "/tmp/ui_ws",
            label: "Project: ui_ws",
            target: { kind: "whole_project", packages: [], nodeIds: ["node-1"] },
          },
          nodeIds: ["node-1"],
          status: "running",
          exitCode: null,
          startedAt: Date.now(),
          lines: [
            { id: 1, stream: "system", line: "$ ros2 launch all" },
            {
              id: 2,
              stream: "stdout",
              line: "[talker-1] [INFO] hello world",
              nodePrefix: "talker-1",
              level: "INFO",
            },
            {
              id: 3,
              stream: "stderr",
              line: "[listener-2] [ERROR] connection timeout",
              nodePrefix: "listener-2",
              level: "ERROR",
            },
          ],
        },
      ],
      activeRunId: "run-1",
    });

    const dom = await render(<BottomPanel />);

    // Clicking file diagnostic jumps to external editor at line 42
    const fileDiagBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("expected ';'")
    )!;
    await clickElement(fileDiagBtn);
    expect(ipcMocks.openInEditor).toHaveBeenCalledWith(
      "/tmp/ui_ws/src/cpp_pkg/src/node.cpp",
      42
    );

    // Clicking model diagnostic selects & focuses node-1 on canvas
    const modelDiagBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Topic '/cmd_vel'")
    )!;
    await clickElement(modelDiagBtn);
    expect(useProjectStore.getState().selected).toEqual({
      kind: "node",
      id: "node-1",
      packageId: "pkg-1",
    });
    expect(useProjectStore.getState().focusTargetId).toBe("node-1");

    // Switch to Run tab and filter by node prefix & log level
    const runTabBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Run")
    )!;
    await clickElement(runTabBtn);
    expect(dom.textContent).toContain("hello world");
    expect(dom.textContent).toContain("connection timeout");

    const nodeFilterSelect = dom.querySelector(
      'select[title="Filter by node prefix"]'
    ) as HTMLSelectElement;
    await setControlValue(nodeFilterSelect, "listener-2");
    expect(dom.textContent).not.toContain("hello world");
    expect(dom.textContent).toContain("connection timeout");
    expect(dom.textContent).toContain("$ ros2 launch all"); // system lines stay visible
  });

  it("GeneratePreviewModal blocks generation on errors and submits hand-edit resolution choices", async () => {
    const previewWithHandEdit: GeneratePreview = {
      hasErrors: false,
      diagnostics: [],
      files: [
        {
          relPath: "src/py_ctrl/package.xml",
          packageId: "pkg-1",
          nodeId: null,
          status: "created",
          content: "<package/>",
          existingContent: null,
          unifiedDiff: "+<package/>",
          nonRegionHash: "h1",
        },
        {
          relPath: "src/py_ctrl/py_ctrl/controller.py",
          packageId: "pkg-1",
          nodeId: "node-1",
          status: "modified_outside_regions",
          content: "class ControllerNode: pass",
          existingContent: "class CustomEdited: pass",
          unifiedDiff: "-class CustomEdited\n+class ControllerNode",
          nonRegionHash: "h2",
        },
      ],
    };

    ipcMocks.applyGenerate.mockResolvedValue({
      project: useProjectStore.getState().project!,
      writtenFiles: ["src/py_ctrl/package.xml"],
      skippedFiles: ["src/py_ctrl/py_ctrl/controller.py"],
      convertedNodeIds: ["node-1"],
    });

    useProjectStore.setState({
      generateModalOpen: true,
      generatePreview: previewWithHandEdit,
    });

    const dom = await render(<GeneratePreviewModal />);
    expect(dom.textContent).toContain("1 modified outside regions");

    // Change hand-edited file resolution from default "skip" to "convert_to_handwritten"
    const actionSelect = dom.querySelector("select") as HTMLSelectElement;
    expect(actionSelect.value).toBe("skip");
    await setControlValue(actionSelect, "convert_to_handwritten");

    const generateBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Generate Files")
    ) as HTMLButtonElement;
    expect(generateBtn.disabled).toBe(false);
    await clickElement(generateBtn);

    expect(ipcMocks.applyGenerate).toHaveBeenCalledWith(expect.anything(), {
      "src/py_ctrl/package.xml": "overwrite",
      "src/py_ctrl/py_ctrl/controller.py": "convert_to_handwritten",
    });

    // Re-open with validation errors -> Generate Files button must be disabled (F1.21)
    await act(async () => {
      useProjectStore.setState({
        generateModalOpen: true,
        generatePreview: { ...previewWithHandEdit, hasErrors: true },
      });
    });
    const domBlocked = await render(<GeneratePreviewModal />);
    expect(domBlocked.textContent).toContain(
      "Generation is blocked while validation errors exist."
    );
    const blockedBtn = Array.from(domBlocked.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Generate Files")
    ) as HTMLButtonElement;
    expect(blockedBtn.disabled).toBe(true);
  });

  it("Inspector renders M4 </> code badges, line jump buttons, convert-to-handwritten prompt, and handwritten source picker", async () => {
    const { project } = makeFixture();
    const projWithCodePort: Project = {
      ...project,
      packages: project.packages.map((p) => ({
        ...p,
        nodes: p.nodes.map((n) => ({
          ...n,
          ports: [
            ...n.ports,
            {
              id: "pt-code",
              kind: "pub",
              channelId: "ch-speed",
              qos: { preset: "default" },
              behavior: null,
              origin: "code",
              codeLocation: {
                file: "src/py_ctrl/py_ctrl/controller.py",
                line: 54,
              },
            },
          ],
        })),
      })),
    };

    useProjectStore.setState({
      project: projWithCodePort,
      selected: { kind: "node", id: "node-1", packageId: "pkg-1" },
    });

    const dom = await render(<Inspector />);
    expect(dom.textContent).toContain("</>");
    expect(dom.textContent).toContain("L54");

    // 1. Clicking L54 jumps external editor directly to line 54 (F4.5, F4.8)
    const lineBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("L54")
    )!;
    await clickElement(lineBtn);
    expect(ipcMocks.openInEditor).toHaveBeenCalledWith(
      "/tmp/ui_ws/src/py_ctrl/py_ctrl/controller.py",
      54
    );

    // 2. Convert generated node to handwritten with region marker stripping (F4.6)
    ipcMocks.convertNodeToHandwritten.mockResolvedValue({
      ...projWithCodePort,
      packages: projWithCodePort.packages.map((p) => ({
        ...p,
        nodes: p.nodes.map((n) => ({
          ...n,
          ownership: "handwritten" as const,
          sourceFile: "py_ctrl/controller.py",
        })),
      })),
    });
    const openConvertBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Convert…")
    )!;
    await clickElement(openConvertBtn);
    expect(dom.textContent).toContain("Remove rosforge:user region markers");

    const confirmConvertBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Convert to Handwritten")
    )!;
    await clickElement(confirmConvertBtn);
    expect(ipcMocks.convertNodeToHandwritten).toHaveBeenCalledWith({
      project: expect.anything(),
      packageId: "pkg-1",
      nodeId: "node-1",
      removeRegionMarkers: true,
    });

    // 3. Select package and add handwritten node from discovered candidate list (F4.7)
    await act(async () => {
      useProjectStore.setState({
        selected: { kind: "package", id: "pkg-1" },
      });
    });
    await render(<Inspector />);
    const openAddHwBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Add…")
    )!;
    await clickElement(openAddHwBtn);

    const candBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("py_ctrl/extra_hw.py")
    )!;
    expect(candBtn).toBeTruthy();
    await clickElement(candBtn);

    ipcMocks.addHandwrittenNode.mockResolvedValue(projWithCodePort);
    const submitAddHwBtn = Array.from(dom.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Add Handwritten Node")
    )!;
    await clickElement(submitAddHwBtn);
    expect(ipcMocks.addHandwrittenNode).toHaveBeenCalledWith({
      project: expect.anything(),
      packageId: "pkg-1",
      sourcePath: "py_ctrl/extra_hw.py",
    });

    // 4. RosNodeCard double-clicking a port row with codeLocation invokes onOpenCodeLocation (F4.8)
    const onOpenCodeLoc = vi.fn();
    const { node } = makeFixture();
    const cardDom = await render(
      <ReactFlowProvider>
        <RosNodeCard
          id="node-1"
          type="rosNode"
          selected={false}
          selectable={true}
          deletable={true}
          draggable={true}
          dragging={false}
          zIndex={1}
          isConnectable={true}
          positionAbsoluteX={0}
          positionAbsoluteY={0}
          data={{
            packageId: "pkg-1",
            lang: "python",
            node,
            ports: [
              {
                id: "pt-code",
                kind: "pub",
                channelName: "/speed",
                interfaceType: "std_msgs/msg/Float64",
                origin: "code",
                behavior: null,
                codeLocation: {
                  file: "src/py_ctrl/py_ctrl/controller.py",
                  line: 54,
                },
              },
            ],
            hasError: false,
            hasWarning: false,
            onOpenCodeLocation: onOpenCodeLoc,
          }}
        />
      </ReactFlowProvider>
    );
    const portRow = Array.from(cardDom.querySelectorAll("div")).find((d) =>
      d.title?.includes("controller.py:54")
    )!;
    expect(portRow).toBeTruthy();
    await act(async () => {
      portRow.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    expect(onOpenCodeLoc).toHaveBeenCalledWith({
      file: "src/py_ctrl/py_ctrl/controller.py",
      line: 54,
    });
  });
});
