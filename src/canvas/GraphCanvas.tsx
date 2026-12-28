import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import {
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type Connection,
  type Edge,
  type EdgeChange,
  type FinalConnectionState,
  type Node,
  type NodeChange,
  type OnSelectionChangeParams,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import {
  Box,
  ChevronRight,
  Clock,
  Cpu,
  ExternalLink,
  FileCode2,
  FolderOpen,
  Play,
  Radio,
  Search,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import type { ChannelKind, CodeLocation, LiveGraph, PortKind, Project } from "../bindings";
import { useAppStore } from "../store/useAppStore";
import { useProjectStore } from "../store/useProjectStore";
import { useRunnerStore } from "../store/useRunnerStore";
import { useLiveStore } from "../store/useLiveStore";
import { buildLiveOverlay, liveGraphToProject, liveShapeKey } from "./liveGraph";
import { LiveStatusBar } from "./LiveStatusBar";
import { ChannelEdge, type ChannelFlowEdge } from "./ChannelEdge";
import { channelColorForType } from "./channelColors";
import { ChannelPillNode, type ChannelFlowNode } from "./ChannelPillNode";
import {
  PACKAGE_MIN_HEIGHT,
  PACKAGE_MIN_WIDTH,
  PKG_PAD_BOTTOM,
  PKG_PAD_LEFT,
  PKG_PAD_RIGHT,
  PKG_PAD_TOP,
  ROS_NODE_WIDTH,
  computeAutoLayout,
  estimateNodeHeight,
} from "./layout";
import { PackageGroupNode, type PackageFlowNode } from "./PackageGroupNode";
import {
  RosNodeCard,
  type ResolvedPortSummary,
  type RosFlowNode,
} from "./RosNodeCard";

type AnyFlowNode = PackageFlowNode | RosFlowNode | ChannelFlowNode;

const nodeTypes = {
  packageGroup: PackageGroupNode,
  rosNode: RosNodeCard,
  channelPill: ChannelPillNode,
};

const edgeTypes = {
  channelEdge: ChannelEdge,
};

interface QuickAddState {
  screenX: number;
  screenY: number;
  flowX: number;
  flowY: number;
  query: string;
}

interface PendingRolePrompt {
  nodeId: string;
  channelId: string;
  channelName: string;
  kind: "service" | "action";
}

interface MeasuredSize {
  width: number;
  height: number;
}

interface NodeContextMenuState {
  screenX: number;
  screenY: number;
  packageId: string;
  nodeId: string;
  nodeName: string;
}

function buildFlowElements(
  project: Project,
  diagnostics: Array<{ severity: string; targetId?: string | null }>,
  onQuickAddNode: (pkgId: string) => void,
  onOpenCodeLocation: (loc: CodeLocation) => void,
  livePositions: Record<string, { x: number; y: number }>,
  measuredSizes: Record<string, MeasuredSize>,
  selectedNodeIds: Set<string>,
  selectedEdgeIds: Set<string>,
  runningNodeIds: Set<string>
): { nodes: AnyFlowNode[]; edges: ChannelFlowEdge[] } {
  const errorTargets = new Set(
    diagnostics
      .filter((d) => d.severity === "error" && d.targetId)
      .map((d) => d.targetId as string)
  );
  const warningTargets = new Set(
    diagnostics
      .filter((d) => d.severity === "warning" && d.targetId)
      .map((d) => d.targetId as string)
  );

  const channelsById = new Map(project.channels.map((c) => [c.id, c]));
  const nodes: AnyFlowNode[] = [];
  const edges: ChannelFlowEdge[] = [];

  for (const pkg of project.packages) {
    let minChildX = PKG_PAD_LEFT;
    let minChildY = PKG_PAD_TOP;
    let maxRight = PACKAGE_MIN_WIDTH;
    let maxBottom = PACKAGE_MIN_HEIGHT;

    pkg.nodes.forEach((n, idx) => {
      const savedPos = project.canvas.positions[n.id] ?? {
        x: PKG_PAD_LEFT,
        y: PKG_PAD_TOP + idx * 160,
      };
      const effPos = livePositions[n.id] ?? {
        x: savedPos.x ?? PKG_PAD_LEFT,
        y: savedPos.y ?? PKG_PAD_TOP + idx * 160,
      };
      const measured = measuredSizes[n.id];
      const nodeW = Math.max(measured?.width ?? 0, ROS_NODE_WIDTH);
      const nodeH = Math.max(measured?.height ?? 0, estimateNodeHeight(n.ports));

      if (effPos.x < minChildX) minChildX = effPos.x;
      if (effPos.y < minChildY) minChildY = effPos.y;
      const rx = effPos.x + nodeW + PKG_PAD_RIGHT;
      const rb = effPos.y + nodeH + PKG_PAD_BOTTOM;
      if (rx > maxRight) maxRight = rx;
      if (rb > maxBottom) maxBottom = rb;
    });

    const expandLeft = Math.max(0, Math.round(PKG_PAD_LEFT - minChildX));
    const expandTop = Math.max(0, Math.round(PKG_PAD_TOP - minChildY));

    const savedPkgPos = project.canvas.positions[pkg.id] ?? { x: 40, y: 60 };
    const effPkgPos = livePositions[pkg.id] ?? {
      x: savedPkgPos.x ?? 40,
      y: savedPkgPos.y ?? 60,
    };

    nodes.push({
      id: pkg.id,
      type: "packageGroup",
      position: effPkgPos,
      selected: selectedNodeIds.has(pkg.id),
      style: { width: Math.round(maxRight), height: Math.round(maxBottom) },
      // MiniMap sizes nodes from these node objects, not the DOM, so hand back what we measured.
      measured: { width: Math.round(maxRight), height: Math.round(maxBottom) },
      data: {
        packageId: pkg.id,
        name: pkg.name,
        lang: pkg.lang,
        nodeCount: pkg.nodes.length,
        hasError: errorTargets.has(pkg.id),
        expandLeft,
        expandTop,
        onQuickAddNode,
      },
    });

    pkg.nodes.forEach((rosNode, idx) => {
      const savedNodePos = project.canvas.positions[rosNode.id] ?? {
        x: PKG_PAD_LEFT,
        y: PKG_PAD_TOP + idx * 160,
      };
      const effNodePos = livePositions[rosNode.id] ?? {
        x: savedNodePos.x ?? PKG_PAD_LEFT,
        y: savedNodePos.y ?? PKG_PAD_TOP + idx * 160,
      };

      const portSummaries: ResolvedPortSummary[] = rosNode.ports.map((pt) => {
        const ch = channelsById.get(pt.channelId);
        return {
          id: pt.id,
          kind: pt.kind,
          channelName: ch?.name ?? "(missing)",
          interfaceType: ch?.type ?? "",
          origin: pt.origin,
          behavior: pt.behavior,
          codeLocation: pt.codeLocation ?? null,
        };
      });

      const nodeHasError =
        errorTargets.has(rosNode.id) ||
        rosNode.ports.some((pt) => errorTargets.has(pt.id)) ||
        rosNode.params.some((pr) => errorTargets.has(pr.id)) ||
        rosNode.timers.some((tm) => errorTargets.has(tm.id));

      const nodeHasWarning =
        warningTargets.has(rosNode.id) ||
        rosNode.ports.some((pt) => warningTargets.has(pt.id)) ||
        rosNode.timers.some((tm) => warningTargets.has(tm.id));

      nodes.push({
        id: rosNode.id,
        type: "rosNode",
        parentId: pkg.id,
        position: effNodePos,
        selected: selectedNodeIds.has(rosNode.id),
        measured: measuredSizes[rosNode.id],
        data: {
          packageId: pkg.id,
          lang: pkg.lang,
          node: rosNode,
          ports: portSummaries,
          hasError: nodeHasError,
          hasWarning: nodeHasWarning,
          isRunning: runningNodeIds.has(rosNode.id),
          onOpenCodeLocation,
        },
      });

      for (const pt of rosNode.ports) {
        const ch = channelsById.get(pt.channelId);
        if (!ch) continue;
        const color = channelColorForType(ch.type);
        const isOutgoing =
          pt.kind === "pub" ||
          pt.kind === "srv_client" ||
          pt.kind === "action_client";
        const labelMap: Record<PortKind, string> = {
          pub: "pub",
          sub: "sub",
          srv_server: "srv",
          srv_client: "call",
          action_server: "act",
          action_client: "goal",
        };
        const edgeId = `port:${pkg.id}:${rosNode.id}:${pt.id}`;
        const isAction =
          pt.kind === "action_client" || pt.kind === "action_server";
        edges.push({
          id: edgeId,
          type: "channelEdge",
          source: isOutgoing ? rosNode.id : ch.id,
          sourceHandle: isOutgoing ? `out:${pt.id}` : "out",
          target: isOutgoing ? ch.id : rosNode.id,
          targetHandle: isOutgoing ? "in" : `in:${pt.id}`,
          selected: selectedEdgeIds.has(edgeId),
          data: {
            label: labelMap[pt.kind],
            color,
            dashed: isAction,
          },
        });
      }
    });
  }

  project.channels.forEach((ch, idx) => {
    const savedPos = project.canvas.positions[ch.id] ?? {
      x: 420,
      y: 90 + idx * 96,
    };
    const effPos = livePositions[ch.id] ?? {
      x: savedPos.x ?? 420,
      y: savedPos.y ?? 90 + idx * 96,
    };
    nodes.push({
      id: ch.id,
      type: "channelPill",
      position: effPos,
      selected: selectedNodeIds.has(ch.id),
      measured: measuredSizes[ch.id],
      data: {
        channel: ch,
        hasError: errorTargets.has(ch.id),
        hasWarning: warningTargets.has(ch.id),
      },
    });
  });

  return { nodes, edges };
}

function GraphCanvasInner({
  searchOpen,
  onCloseSearch,
}: {
  searchOpen: boolean;
  onCloseSearch: () => void;
}) {
  const project = useProjectStore((s) => s.project);
  const diagnostics = useProjectStore((s) => s.diagnostics);
  const storeSelected = useProjectStore((s) => s.selected);
  const focusTargetId = useProjectStore((s) => s.focusTargetId);
  const requestFocusTarget = useProjectStore((s) => s.requestFocusTarget);
  const setSelected = useProjectStore((s) => s.setSelected);
  const setPositions = useProjectStore((s) => s.setPositions);
  const addPackage = useProjectStore((s) => s.addPackage);
  const addNode = useProjectStore((s) => s.addNode);
  const addChannel = useProjectStore((s) => s.addChannel);
  const moveNodeToPackage = useProjectStore((s) => s.moveNodeToPackage);
  const connectNodeAndChannel = useProjectStore((s) => s.connectNodeAndChannel);
  const deletePort = useProjectStore((s) => s.deletePort);
  const deleteIds = useProjectStore((s) => s.deleteIds);
  const duplicateIds = useProjectStore((s) => s.duplicateIds);
  const setWorkspaceModalOpen = useProjectStore((s) => s.setWorkspaceModalOpen);
  const openWorkspace = useProjectStore((s) => s.openWorkspace);
  const createExampleWorkspace = useProjectStore((s) => s.createExampleWorkspace);
  const settings = useAppStore((s) => s.settings);
  const theme = settings.theme;
  const runs = useRunnerStore((s) => s.runs);
  const building = useRunnerStore((s) => s.building);
  const runSingleNode = useRunnerStore((s) => s.runSingleNode);
  const openNodeSource = useRunnerStore((s) => s.openNodeSource);
  const openCodeLocation = useRunnerStore((s) => s.openCodeLocation);

  const liveEnabled = useLiveStore((s) => s.enabled);
  const liveGraph = useLiveStore((s) => s.graph);
  const liveView = useLiveStore((s) => s.view);
  const hideInternals = useLiveStore((s) => s.hideInternals);

  const rf = useReactFlow();
  const wrapperRef = useRef<HTMLDivElement>(null);

  const [quickAdd, setQuickAdd] = useState<QuickAddState | null>(null);
  const [rolePrompt, setRolePrompt] = useState<PendingRolePrompt | null>(null);
  const [nodeMenu, setNodeMenu] = useState<NodeContextMenuState | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [livePositions, setLivePositions] = useState<
    Record<string, { x: number; y: number }>
  >({});
  const [measuredSizes, setMeasuredSizes] = useState<
    Record<string, MeasuredSize>
  >({});
  const [selectedNodeIds, setSelectedNodeIds] = useState<Set<string>>(
    () => new Set()
  );
  const [selectedEdgeIds, setSelectedEdgeIds] = useState<Set<string>>(
    () => new Set()
  );

  const runningNodeIds = useMemo(() => {
    const ids = new Set<string>();
    for (const r of runs) {
      if (r.status === "running") {
        for (const nid of r.nodeIds) ids.add(nid);
      }
    }
    return ids;
  }, [runs]);

  useEffect(() => {
    if (!storeSelected) {
      setSelectedNodeIds((prev) => (prev.size === 0 ? prev : new Set()));
      return;
    }
    const targetId =
      storeSelected.kind === "port" ? storeSelected.nodeId : storeSelected.id;
    setSelectedNodeIds((prev) => {
      if (prev.size === 1 && prev.has(targetId)) return prev;
      return new Set([targetId]);
    });
  }, [storeSelected]);

  const handleQuickAddNode = useCallback(
    (pkgId: string) => {
      addNode(pkgId);
    },
    [addNode]
  );

  const handleOpenCodeLocation = useCallback(
    (loc: CodeLocation) => {
      void openCodeLocation(loc);
    },
    [openCodeLocation]
  );

  const overlay = useMemo(
    () =>
      project && liveEnabled && liveGraph
        ? buildLiveOverlay(project, liveGraph, hideInternals)
        : null,
    [project, liveEnabled, liveGraph, hideInternals]
  );

  const { nodes, edges } = useMemo(() => {
    if (!project) return { nodes: [], edges: [] };
    const built = buildFlowElements(
      overlay?.project ?? project,
      diagnostics,
      handleQuickAddNode,
      handleOpenCodeLocation,
      livePositions,
      measuredSizes,
      selectedNodeIds,
      selectedEdgeIds,
      runningNodeIds
    );
    if (!overlay) return built;
    const { ghostIds, nodeStates } = overlay;
    return {
      nodes: built.nodes.map((n): AnyFlowNode => {
        if (ghostIds.has(n.id)) {
          return markReadOnly({ ...n, draggable: false, selectable: false, deletable: false, connectable: false, className: "rf-ghost" });
        }
        const state = nodeStates.get(n.id);
        return state ? { ...n, className: `rf-live-${state}` } : n;
      }),
      edges: built.edges.map((e) =>
        ghostIds.has(e.source) || ghostIds.has(e.target)
          ? { ...e, selectable: false, deletable: false, data: { ...e.data!, dashed: true } }
          : e
      ),
    };
  }, [
    project,
    overlay,
    diagnostics,
    handleQuickAddNode,
    handleOpenCodeLocation,
    livePositions,
    measuredSizes,
    selectedNodeIds,
    selectedEdgeIds,
    runningNodeIds,
  ]);

  useEffect(() => {
    if (!focusTargetId || !project) return;
    const targetNode = rf.getNode(focusTargetId);
    if (targetNode) {
      void rf.fitView({ nodes: [targetNode], padding: 0.4, duration: 220 });
    }
    requestFocusTarget(null);
  }, [focusTargetId, project, rf, requestFocusTarget]);

  // Blender + RosForge Canvas Shortcuts: Shift+A Add Menu, Shift+D / Ctrl+D Duplicate, X / Delete
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        target?.isContentEditable
      ) {
        return;
      }
      if (!project) return;
      const live = useLiveStore.getState();
      if (live.enabled && live.view === "live") return;

      // Shift+A: Blender Node Editor Add Menu
      if (e.shiftKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        const rect = wrapperRef.current?.getBoundingClientRect();
        const cx = (rect?.width ?? 640) / 2 - 100;
        const cy = Math.max(48, (rect?.height ?? 480) / 3);
        const flowPos = rf.screenToFlowPosition({
          x: (rect?.left ?? 0) + cx,
          y: (rect?.top ?? 0) + cy,
        });
        setNodeMenu(null);
        setQuickAdd({
          screenX: Math.round(cx),
          screenY: Math.round(cy),
          flowX: Math.round(flowPos.x),
          flowY: Math.round(flowPos.y),
          query: "",
        });
        return;
      }

      const activeNodeIds =
        selectedNodeIds.size > 0
          ? Array.from(selectedNodeIds)
          : storeSelected && storeSelected.kind !== "port"
            ? [storeSelected.id]
            : [];

      if (
        ((e.ctrlKey || e.metaKey) || (e.shiftKey && !e.altKey)) &&
        e.key.toLowerCase() === "d"
      ) {
        if (activeNodeIds.length > 0) {
          e.preventDefault();
          duplicateIds(activeNodeIds);
        }
      } else if (e.key === "Delete" || e.key === "Backspace") {
        if (selectedEdgeIds.size > 0 || activeNodeIds.length > 0) {
          e.preventDefault();
          if (selectedEdgeIds.size > 0) {
            for (const edgeId of selectedEdgeIds) {
              const parts = edgeId.split(":");
              if (parts[0] === "port" && parts.length === 4) {
                deletePort(parts[1], parts[2], parts[3]);
              }
            }
            setSelectedEdgeIds(new Set());
          }
          if (activeNodeIds.length > 0) {
            deleteIds(activeNodeIds);
            setSelectedNodeIds(new Set());
          }
        }
      } else if (e.key === "Escape") {
        setQuickAdd(null);
        setRolePrompt(null);
        setNodeMenu(null);
        if (searchOpen) onCloseSearch();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    project,
    rf,
    selectedNodeIds,
    selectedEdgeIds,
    storeSelected,
    duplicateIds,
    deleteIds,
    deletePort,
    searchOpen,
    onCloseSearch,
  ]);

  const onNodesChange = useCallback((changes: NodeChange<AnyFlowNode>[]) => {
    const dragUpdates: Record<string, { x: number; y: number }> = {};
    let hasDrag = false;
    const dimUpdates: Record<string, MeasuredSize> = {};
    let hasDim = false;
    let selectChanges: Array<{ id: string; selected: boolean }> | null = null;

    for (const ch of changes) {
      if (ch.type === "position" && ch.position && ch.dragging) {
        dragUpdates[ch.id] = ch.position;
        hasDrag = true;
      } else if (ch.type === "select") {
        if (!selectChanges) selectChanges = [];
        selectChanges.push({ id: ch.id, selected: ch.selected });
      } else if (ch.type === "dimensions" && ch.dimensions) {
        const w = Math.round(ch.dimensions.width);
        const h = Math.round(ch.dimensions.height);
        if (w > 0 && h > 0) {
          dimUpdates[ch.id] = { width: w, height: h };
          hasDim = true;
        }
      }
    }

    if (hasDrag) {
      setLivePositions((prev) => ({ ...prev, ...dragUpdates }));
    }
    if (hasDim) {
      setMeasuredSizes((prev) => {
        let changed = false;
        const next = { ...prev };
        for (const [id, sz] of Object.entries(dimUpdates)) {
          const cur = prev[id];
          if (!cur || cur.width !== sz.width || cur.height !== sz.height) {
            next[id] = sz;
            changed = true;
          }
        }
        return changed ? next : prev;
      });
    }
    if (selectChanges) {
      setSelectedNodeIds((prev) => {
        const next = new Set(prev);
        for (const sc of selectChanges) {
          if (sc.selected) next.add(sc.id);
          else next.delete(sc.id);
        }
        return next;
      });
    }
  }, []);

  const onEdgesChange = useCallback((changes: EdgeChange<ChannelFlowEdge>[]) => {
    let selectChanges: Array<{ id: string; selected: boolean }> | null = null;
    for (const ch of changes) {
      if (ch.type === "select") {
        if (!selectChanges) selectChanges = [];
        selectChanges.push({ id: ch.id, selected: ch.selected });
      }
    }
    if (selectChanges) {
      setSelectedEdgeIds((prev) => {
        const next = new Set(prev);
        for (const sc of selectChanges) {
          if (sc.selected) next.add(sc.id);
          else next.delete(sc.id);
        }
        return next;
      });
    }
  }, []);

  const onNodeDragStop = useCallback(
    (_event: ReactMouseEvent | MouseEvent | TouchEvent, draggedNode: Node) => {
      setLivePositions((prev) => {
        if (!(draggedNode.id in prev)) return prev;
        const next = { ...prev };
        delete next[draggedNode.id];
        return next;
      });

      if (!project) return;

      if (draggedNode.type === "rosNode" && draggedNode.parentId) {
        const currentPkg = project.packages.find((p) => p.id === draggedNode.parentId);
        const currentPkgPos = project.canvas.positions[draggedNode.parentId] ?? {
          x: 40,
          y: 60,
        };
        const absX = (currentPkgPos.x ?? 0) + draggedNode.position.x;
        const absY = (currentPkgPos.y ?? 0) + draggedNode.position.y;

        for (const otherPkg of project.packages) {
          if (otherPkg.id === draggedNode.parentId) continue;
          const otherFlowNode = rf.getNode(otherPkg.id);
          const ox =
            otherFlowNode?.position.x ?? project.canvas.positions[otherPkg.id]?.x ?? 0;
          const oy =
            otherFlowNode?.position.y ?? project.canvas.positions[otherPkg.id]?.y ?? 0;
          const ow = Number(
            otherFlowNode?.measured?.width ??
              otherFlowNode?.style?.width ??
              PACKAGE_MIN_WIDTH
          );
          const oh = Number(
            otherFlowNode?.measured?.height ??
              otherFlowNode?.style?.height ??
              PACKAGE_MIN_HEIGHT
          );

          if (absX >= ox && absX <= ox + ow && absY >= oy && absY <= oy + oh) {
            const confirmed = window.confirm(
              `Move node '${
                (draggedNode.data as { node?: { name: string } }).node?.name ?? ""
              }' from '${currentPkg?.name ?? ""}' to package '${otherPkg.name}'?`
            );
            if (confirmed) {
              moveNodeToPackage(draggedNode.id, draggedNode.parentId, otherPkg.id, {
                x: Math.max(PKG_PAD_LEFT, Math.round(absX - ox)),
                y: Math.max(PKG_PAD_TOP, Math.round(absY - oy)),
              });
              return;
            }
          }
        }

        if (currentPkg) {
          const updatedChildX = Math.round(draggedNode.position.x);
          const updatedChildY = Math.round(draggedNode.position.y);

          let minX = updatedChildX;
          let minY = updatedChildY;
          currentPkg.nodes.forEach((n, idx) => {
            if (n.id === draggedNode.id) return;
            const p = project.canvas.positions[n.id] ?? {
              x: PKG_PAD_LEFT,
              y: PKG_PAD_TOP + idx * 160,
            };
            if ((p.x ?? PKG_PAD_LEFT) < minX) minX = p.x ?? PKG_PAD_LEFT;
            if ((p.y ?? PKG_PAD_TOP) < minY) minY = p.y ?? PKG_PAD_TOP;
          });

          const shiftX = minX < PKG_PAD_LEFT ? PKG_PAD_LEFT - minX : 0;
          const shiftY = minY < PKG_PAD_TOP ? PKG_PAD_TOP - minY : 0;

          if (shiftX > 0 || shiftY > 0) {
            const batch: Record<string, { x: number; y: number }> = {
              [currentPkg.id]: {
                x: Math.round((currentPkgPos.x ?? 40) - shiftX),
                y: Math.round((currentPkgPos.y ?? 60) - shiftY),
              },
            };
            currentPkg.nodes.forEach((n, idx) => {
              const baseX =
                n.id === draggedNode.id
                  ? updatedChildX
                  : (project.canvas.positions[n.id]?.x ?? PKG_PAD_LEFT);
              const baseY =
                n.id === draggedNode.id
                  ? updatedChildY
                  : (project.canvas.positions[n.id]?.y ?? PKG_PAD_TOP + idx * 160);
              batch[n.id] = {
                x: Math.round(baseX + shiftX),
                y: Math.round(baseY + shiftY),
              };
            });
            setPositions(batch);
            return;
          }
        }
      }

      setPositions({
        [draggedNode.id]: {
          x: Math.round(draggedNode.position.x),
          y: Math.round(draggedNode.position.y),
        },
      });
    },
    [project, rf, moveNodeToPackage, setPositions]
  );

  const onConnect = useCallback(
    (connection: Connection) => {
      if (!project || !connection.source || !connection.target) return;
      const srcId = connection.source;
      const tgtId = connection.target;

      const srcCh = project.channels.find((c) => c.id === srcId);
      const tgtCh = project.channels.find((c) => c.id === tgtId);
      const findNode = (id: string) => {
        for (const p of project.packages) {
          const found = p.nodes.find((n) => n.id === id);
          if (found) return found;
        }
        return null;
      };
      const srcNode = findNode(srcId);
      const tgtNode = findNode(tgtId);
      if (
        srcNode?.ownership === "handwritten" ||
        tgtNode?.ownership === "handwritten"
      ) {
        const hw = srcNode?.ownership === "handwritten" ? srcNode : tgtNode!;
        useProjectStore
          .getState()
          .appendLog(
            "warn",
            `Handwritten node '${hw.name}' structure is owned by source code; edit its source file to add ports.`
          );
        return;
      }

      if (srcNode && tgtCh) {
        if (tgtCh.kind === "topic") {
          connectNodeAndChannel(srcId, tgtCh.id, "pub");
        } else {
          setRolePrompt({
            nodeId: srcId,
            channelId: tgtCh.id,
            channelName: tgtCh.name,
            kind: tgtCh.kind,
          });
        }
        return;
      }

      if (srcCh && tgtNode) {
        if (srcCh.kind === "topic") {
          connectNodeAndChannel(tgtId, srcCh.id, "sub");
        } else {
          setRolePrompt({
            nodeId: tgtId,
            channelId: srcCh.id,
            channelName: srcCh.name,
            kind: srcCh.kind,
          });
        }
      }
    },
    [project, connectNodeAndChannel]
  );

  const onConnectEnd = useCallback(
    (event: MouseEvent | TouchEvent, state: FinalConnectionState) => {
      if (!project || state.isValid || !state.fromNode) return;
      if (state.fromNode.type !== "rosNode") return;
      const fromData = state.fromNode.data as { node?: { ownership?: string; name?: string } };
      if (fromData?.node?.ownership === "handwritten") {
        return;
      }

      const clientX =
        "changedTouches" in event ? event.changedTouches[0].clientX : event.clientX;
      const clientY =
        "changedTouches" in event ? event.changedTouches[0].clientY : event.clientY;
      const flowPos = rf.screenToFlowPosition({ x: clientX, y: clientY });
      const chId = addChannel("topic", {
        x: Math.round(flowPos.x),
        y: Math.round(flowPos.y),
      });
      if (chId) {
        const portKind: PortKind =
          state.fromHandle?.type === "source" ? "pub" : "sub";
        connectNodeAndChannel(state.fromNode.id, chId, portKind);
      }
    },
    [project, rf, addChannel, connectNodeAndChannel]
  );

  const onEdgesDelete = useCallback(
    (deleted: Edge[]) => {
      for (const edge of deleted) {
        const parts = edge.id.split(":");
        if (parts[0] === "port" && parts.length === 4) {
          deletePort(parts[1], parts[2], parts[3]);
        }
      }
    },
    [deletePort]
  );

  const onSelectionChange = useCallback(
    ({ nodes: selNodes }: OnSelectionChangeParams) => {
      if (!project) return;
      if (selNodes.length === 0) {
        setSelected(null);
        return;
      }
      if (selNodes.length !== 1) return;
      const first = selNodes[0];
      if (first.type === "packageGroup") {
        setSelected({ kind: "package", id: first.id });
      } else if (first.type === "rosNode" && first.parentId) {
        setSelected({ kind: "node", id: first.id, packageId: first.parentId });
      } else if (first.type === "channelPill") {
        setSelected({ kind: "channel", id: first.id });
      }
    },
    [project, setSelected]
  );

  const onDragOver = useCallback((e: DragEvent) => {
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
  }, []);

  const onDrop = useCallback(
    (e: DragEvent) => {
      e.preventDefault();
      if (!project) return;
      const paletteKind = e.dataTransfer.getData("application/rosforge-item");
      if (!paletteKind) return;

      const pos = rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      const rounded = { x: Math.round(pos.x), y: Math.round(pos.y) };

      if (paletteKind === "package_python") {
        addPackage("python", rounded);
      } else if (paletteKind === "package_cpp") {
        addPackage("cpp", rounded);
      } else if (paletteKind === "node") {
        let targetPkgId: string | null = null;
        let relPos = { x: PKG_PAD_LEFT, y: PKG_PAD_TOP };
        for (const pkg of project.packages) {
          const fn = rf.getNode(pkg.id);
          const px = fn?.position.x ?? project.canvas.positions[pkg.id]?.x ?? 0;
          const py = fn?.position.y ?? project.canvas.positions[pkg.id]?.y ?? 0;
          const pw = Number(
            fn?.measured?.width ?? fn?.style?.width ?? PACKAGE_MIN_WIDTH
          );
          const ph = Number(
            fn?.measured?.height ?? fn?.style?.height ?? PACKAGE_MIN_HEIGHT
          );
          if (
            rounded.x >= px &&
            rounded.x <= px + pw &&
            rounded.y >= py &&
            rounded.y <= py + ph
          ) {
            targetPkgId = pkg.id;
            relPos = {
              x: Math.max(PKG_PAD_LEFT, Math.round(rounded.x - px)),
              y: Math.max(PKG_PAD_TOP, Math.round(rounded.y - py)),
            };
            break;
          }
        }
        if (!targetPkgId) {
          targetPkgId =
            project.packages[0]?.id ??
            addPackage("python", {
              x: rounded.x - PKG_PAD_LEFT,
              y: rounded.y - PKG_PAD_TOP,
            });
        }
        if (targetPkgId) {
          addNode(targetPkgId, relPos);
        }
      } else if (
        paletteKind === "topic" ||
        paletteKind === "service" ||
        paletteKind === "action"
      ) {
        addChannel(paletteKind as ChannelKind, rounded);
      }
    },
    [project, rf, addPackage, addNode, addChannel]
  );

  const onPaneDoubleClick = useCallback(
    (e: ReactMouseEvent) => {
      if (!project) return;
      const target = e.target as HTMLElement;
      if (!target.classList.contains("react-flow__pane")) return;
      const rect = wrapperRef.current?.getBoundingClientRect();
      const flowPos = rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      setNodeMenu(null);
      setQuickAdd({
        screenX: e.clientX - (rect?.left ?? 0),
        screenY: e.clientY - (rect?.top ?? 0),
        flowX: Math.round(flowPos.x),
        flowY: Math.round(flowPos.y),
        query: "",
      });
    },
    [project, rf]
  );

  const onNodeContextMenu = useCallback(
    (e: ReactMouseEvent, node: Node) => {
      if (!project || node.type !== "rosNode" || !node.parentId) return;
      e.preventDefault();
      const pkg = project.packages.find((p) => p.id === node.parentId);
      const rosNode = pkg?.nodes.find((n) => n.id === node.id);
      if (!pkg || !rosNode) return;
      const rect = wrapperRef.current?.getBoundingClientRect();
      const maxX = Math.max(16, (rect?.width ?? 400) - 210);
      const maxY = Math.max(16, (rect?.height ?? 300) - 130);
      const screenX = Math.min(Math.max(8, e.clientX - (rect?.left ?? 0)), maxX);
      const screenY = Math.min(Math.max(8, e.clientY - (rect?.top ?? 0)), maxY);
      setQuickAdd(null);
      setSelected({ kind: "node", id: rosNode.id, packageId: pkg.id });
      setNodeMenu({
        screenX,
        screenY,
        packageId: pkg.id,
        nodeId: rosNode.id,
        nodeName: rosNode.name,
      });
    },
    [project, setSelected]
  );

  const searchMatches = useMemo(() => {
    if (!project || !searchOpen) return [];
    const q = searchQuery.trim().toLowerCase();
    const results: Array<{
      id: string;
      label: string;
      subtitle: string;
      sel: () => void;
    }> = [];
    for (const pkg of project.packages) {
      if (!q || pkg.name.toLowerCase().includes(q)) {
        results.push({
          id: pkg.id,
          label: pkg.name,
          subtitle: `Package (${pkg.lang})`,
          sel: () => setSelected({ kind: "package", id: pkg.id }),
        });
      }
      for (const n of pkg.nodes) {
        if (!q || n.name.toLowerCase().includes(q)) {
          results.push({
            id: n.id,
            label: n.name,
            subtitle: `Node · ${pkg.name}`,
            sel: () => setSelected({ kind: "node", id: n.id, packageId: pkg.id }),
          });
        }
      }
    }
    for (const ch of project.channels) {
      if (
        !q ||
        ch.name.toLowerCase().includes(q) ||
        ch.type.toLowerCase().includes(q)
      ) {
        results.push({
          id: ch.id,
          label: ch.name,
          subtitle: `${ch.kind} · ${ch.type}`,
          sel: () => setSelected({ kind: "channel", id: ch.id }),
        });
      }
    }
    return results.slice(0, 12);
  }, [project, searchOpen, searchQuery, setSelected]);

  if (liveEnabled && liveView === "live") {
    return (
      <div
        style={{ backgroundColor: "var(--bl-canvas-bg)" }}
        className="relative h-full w-full flex-1"
      >
        {liveGraph ? (
          <LiveGraphView
            graph={liveGraph}
            hideInternals={hideInternals}
            name={project?.name ?? "live"}
            dark={theme === "dark"}
          />
        ) : null}
        <LiveStatusBar />
      </div>
    );
  }

  // Blender Splash-Style Empty Workspace Screen (SPEC §5)
  if (!project) {
    return (
      <div
        style={{ backgroundColor: "var(--bl-canvas-bg)" }}
        className="relative flex min-w-0 flex-1 items-center justify-center p-6 select-none"
      >
        <div
          style={{
            backgroundImage:
              "radial-gradient(var(--bl-canvas-dot-minor) 1px, transparent 1px)",
            backgroundSize: "20px 20px",
          }}
          className="pointer-events-none absolute inset-0"
        />

        <div className="bl-menu relative z-10 w-full max-w-[440px] overflow-hidden">
          <div className="flex items-center justify-between border-b border-[var(--bl-border-hard)] bg-[var(--bl-header-bg)] px-3.5 py-2">
            <span className="text-[12px] font-semibold tracking-wide text-[var(--bl-text-hi)]">
              RosForge Node Editor
            </span>
            <span className="font-mono text-[10px] text-[var(--bl-text-dim)]">
              ROS 2 Jazzy
            </span>
          </div>

          <div className="space-y-3 p-4">
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => setWorkspaceModalOpen(true)}
                className="bl-btn-primary h-7 justify-start px-2.5"
              >
                <FolderOpen className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">Open Workspace…</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  const defaultPath =
                    useAppStore.getState().settings.defaultWorkspace ||
                    "~/rosforge_demo_ws";
                  void createExampleWorkspace(defaultPath);
                }}
                className="bl-btn h-7 justify-start px-2.5"
              >
                <FileCode2 className="h-3.5 w-3.5 shrink-0 text-[#86b86b]" />
                <span className="truncate">Talker/Listener Demo</span>
              </button>
            </div>

            {settings.recentWorkspaces.length > 0 && (
              <div className="space-y-1 border-t border-[var(--bl-input-border)] pt-2.5">
                <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                  <Clock className="h-3 w-3" />
                  Recent Workspaces
                </div>
                <div className="max-h-36 space-y-[2px] overflow-y-auto rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-1">
                  {settings.recentWorkspaces.slice(0, 6).map((ws) => (
                    <button
                      key={ws}
                      type="button"
                      onClick={() => void openWorkspace(ws)}
                      className="bl-menu-item py-1 font-mono text-[11px]"
                    >
                      <span className="truncate">{ws}</span>
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-x-3 border-t border-[var(--bl-input-border)] pt-2 text-[10px] text-[var(--bl-text-dim)]">
              <span>ament_python · ament_cmake</span>
              <span className="font-mono">Shift+A Add · Ctrl+G Generate</span>
            </div>
          </div>
        </div>
      </div>
    );
  }

  const totalNodes = project.packages.reduce((acc, p) => acc + p.nodes.length, 0);

  const quickAddItems = [
    {
      id: "package_python",
      category: "Container",
      label: "Python Package",
      icon: Box,
      dot: "#b38340",
      run: () => addPackage("python", { x: quickAdd!.flowX, y: quickAdd!.flowY }),
    },
    {
      id: "package_cpp",
      category: "Container",
      label: "C++ Package",
      icon: Box,
      dot: "#4b82b8",
      run: () => addPackage("cpp", { x: quickAdd!.flowX, y: quickAdd!.flowY }),
    },
    {
      id: "node",
      category: "Node",
      label: "ROS Node",
      icon: Cpu,
      dot: "#63c763",
      run: () => {
        const pkgId =
          project.packages[0]?.id ??
          addPackage("python", {
            x: quickAdd!.flowX - 22,
            y: quickAdd!.flowY - 46,
          });
        if (pkgId) addNode(pkgId);
      },
    },
    {
      id: "topic",
      category: "Channel",
      label: "Topic Channel",
      icon: Radio,
      dot: "#70b2ff",
      run: () => addChannel("topic", { x: quickAdd!.flowX, y: quickAdd!.flowY }),
    },
    {
      id: "service",
      category: "Channel",
      label: "Service Channel",
      icon: Wrench,
      dot: "#cca6d6",
      run: () => addChannel("service", { x: quickAdd!.flowX, y: quickAdd!.flowY }),
    },
    {
      id: "action",
      category: "Channel",
      label: "Action Channel",
      icon: Zap,
      dot: "#00d6a3",
      run: () => addChannel("action", { x: quickAdd!.flowX, y: quickAdd!.flowY }),
    },
  ].filter(
    (item) =>
      !quickAdd?.query.trim() ||
      item.label.toLowerCase().includes(quickAdd.query.trim().toLowerCase()) ||
      item.category.toLowerCase().includes(quickAdd.query.trim().toLowerCase())
  );

  return (
    <div
      ref={wrapperRef}
      style={{ backgroundColor: "var(--bl-canvas-bg)" }}
      className="relative h-full w-full flex-1"
      onDoubleClick={onPaneDoubleClick}
    >
      <ReactFlow
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        colorMode={theme === "dark" ? "dark" : "light"}
        onNodesChange={onNodesChange}
        onEdgesChange={onEdgesChange}
        onNodeDragStop={onNodeDragStop}
        onNodeClick={() => setNodeMenu(null)}
        onNodeContextMenu={onNodeContextMenu}
        onConnect={onConnect}
        onConnectEnd={onConnectEnd}
        onEdgesDelete={onEdgesDelete}
        onSelectionChange={onSelectionChange}
        onPaneClick={() => {
          setSelected(null);
          setSelectedNodeIds(new Set());
          setSelectedEdgeIds(new Set());
          setQuickAdd(null);
          setNodeMenu(null);
        }}
        onDragOver={onDragOver}
        onDrop={onDrop}
        fitView
        fitViewOptions={{ padding: 0.2 }}
        selectionOnDrag
        panOnScroll
        deleteKeyCode={null}
      >
        {/* Blender 2-level SpaceNode grid (`grid_levels`) */}
        <Background
          id="bl-grid-minor"
          variant={BackgroundVariant.Dots}
          gap={20}
          size={1}
          color={theme === "dark" ? "#2a2a2a" : "#c5c5c5"}
        />
        <Background
          id="bl-grid-major"
          variant={BackgroundVariant.Dots}
          gap={100}
          size={1.6}
          color={theme === "dark" ? "#3b3b3b" : "#a8a8a8"}
        />
        <MiniMap
          pannable
          zoomable
          nodeColor={(n) => {
            if (n.type === "packageGroup") {
              return theme === "dark" ? "#252525" : "#d0d0d0";
            }
            if (n.type === "channelPill") return "#70b2ff";
            return "#6b4c24";
          }}
          maskColor={
            theme === "dark" ? "rgba(18, 18, 18, 0.72)" : "rgba(210, 210, 210, 0.65)"
          }
        />
        <Controls showInteractive={false} />
      </ReactFlow>

      {liveEnabled && <LiveStatusBar />}

      {/* Blender SpaceNode Top-Left Node Tree Path Breadcrumb (`draw_tree_path`) */}
      <div className="pointer-events-none absolute left-3 top-2.5 z-10 flex items-center gap-1 font-mono text-[11px] text-[var(--bl-text-muted)] opacity-85 select-none">
        <span>NodeTree</span>
        <ChevronRight className="h-3 w-3 opacity-60" />
        <span className="text-[var(--bl-text)]">{project.name}</span>
        <ChevronRight className="h-3 w-3 opacity-60" />
        <span className="text-[10px] text-[var(--bl-text-dim)]">
          {project.packages.length} pkg · {totalNodes} node · {project.channels.length} ch
        </span>
      </div>

      {/* Right-click ROS Node Context Menu */}
      {nodeMenu && (
        <div
          style={{ left: nodeMenu.screenX, top: nodeMenu.screenY }}
          className="bl-menu absolute z-30 w-52 p-1"
        >
          <div className="mb-1 flex items-center justify-between border-b border-[var(--bl-input-border)] px-2 py-1">
            <span className="truncate font-mono text-[11px] font-medium text-[var(--bl-text-hi)]">
              {nodeMenu.nodeName}
            </span>
            {runningNodeIds.has(nodeMenu.nodeId) && (
              <span className="inline-flex items-center gap-1 font-mono text-[9.5px] text-[#78f244]">
                <span className="h-1.5 w-1.5 rounded-full bg-[#78f244]" />
                active
              </span>
            )}
          </div>
          <button
            type="button"
            disabled={building}
            onClick={() => {
              const pkg = project.packages.find((p) => p.id === nodeMenu.packageId);
              const rosNode = pkg?.nodes.find((n) => n.id === nodeMenu.nodeId);
              setNodeMenu(null);
              if (pkg && rosNode) {
                void runSingleNode(pkg, rosNode);
              }
            }}
            className="bl-menu-item"
          >
            <span className="inline-flex items-center gap-2">
              <Play className="h-3 w-3 text-[#78f244]" />
              Run Node (ros2 run)
            </span>
          </button>
          <button
            type="button"
            onClick={() => {
              const pkg = project.packages.find((p) => p.id === nodeMenu.packageId);
              const rosNode = pkg?.nodes.find((n) => n.id === nodeMenu.nodeId);
              setNodeMenu(null);
              if (pkg && rosNode) {
                void openNodeSource(pkg, rosNode);
              }
            }}
            className="bl-menu-item"
          >
            <span className="inline-flex items-center gap-2">
              <ExternalLink className="h-3 w-3 text-[#70b2ff]" />
              Open Source in Editor
            </span>
          </button>
        </div>
      )}

      {/* Ctrl+F Canvas Search Overlay */}
      {searchOpen && (
        <div className="bl-menu absolute left-1/2 top-3 z-30 w-80 -translate-x-1/2 p-1.5">
          <div className="flex items-center gap-1.5 border-b border-[var(--bl-input-border)] px-1.5 pb-1.5">
            <Search className="h-3.5 w-3.5 text-[var(--bl-text-dim)]" />
            <input
              autoFocus
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search node tree…"
              className="flex-1 bg-transparent text-[11.5px] text-[var(--bl-text-hi)] outline-none"
            />
            <button
              type="button"
              onClick={onCloseSearch}
              className="rounded-[2px] p-0.5 text-[var(--bl-text-muted)] hover:bg-[var(--bl-btn-bg)]"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
          <div className="mt-1 max-h-56 space-y-[1px] overflow-y-auto">
            {searchMatches.length === 0 ? (
              <div className="px-2 py-2.5 text-center text-[11px] text-[var(--bl-text-dim)]">
                No matching nodes or channels
              </div>
            ) : (
              searchMatches.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => {
                    m.sel();
                    requestFocusTarget(m.id);
                    onCloseSearch();
                  }}
                  className="bl-menu-item"
                >
                  <span className="truncate font-mono">{m.label}</span>
                  <span className="ml-2 shrink-0 text-[10px] opacity-70">
                    {m.subtitle}
                  </span>
                </button>
              ))
            )}
          </div>
        </div>
      )}

      {/* Blender Shift+A / Double-Click Add Menu */}
      {quickAdd && (
        <div
          style={{ left: quickAdd.screenX, top: quickAdd.screenY }}
          className="bl-menu absolute z-30 w-52 p-1"
        >
          <div className="mb-1 flex items-center justify-between px-2 pt-0.5 text-[10px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
            <span>Add</span>
            <span className="font-mono">Shift+A</span>
          </div>
          <input
            autoFocus
            type="text"
            value={quickAdd.query}
            onChange={(e) => setQuickAdd({ ...quickAdd, query: e.target.value })}
            placeholder="Search…"
            className="bl-input mb-1"
          />
          <div className="space-y-[1px]">
            {quickAddItems.map((item) => {
              const Icon = item.icon;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => {
                    item.run();
                    setQuickAdd(null);
                  }}
                  className="bl-menu-item"
                >
                  <span className="inline-flex items-center gap-2">
                    <span
                      style={{ backgroundColor: item.dot }}
                      className="h-2 w-2 shrink-0 rounded-full"
                    />
                    <Icon className="h-3 w-3 opacity-80" />
                    <span>{item.label}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}

      {/* Service / Action Server vs Client Prompt */}
      {rolePrompt && (
        <div className="absolute inset-0 z-40 flex items-center justify-center bg-black/55">
          <div className="bl-menu w-76 p-3.5">
            <div className="text-[12px] font-semibold text-[var(--bl-text-hi)]">
              Connect {rolePrompt.kind === "service" ? "Service" : "Action"} Socket
            </div>
            <p className="mt-1 text-[11px] text-[var(--bl-text-muted)]">
              Select socket role for{" "}
              <code className="font-mono text-[#70b2ff]">
                {rolePrompt.channelName}
              </code>
              :
            </p>
            <div className="mt-3 flex gap-1.5">
              <button
                type="button"
                onClick={() => {
                  connectNodeAndChannel(
                    rolePrompt.nodeId,
                    rolePrompt.channelId,
                    rolePrompt.kind === "service" ? "srv_server" : "action_server"
                  );
                  setRolePrompt(null);
                }}
                className="bl-btn-primary flex-1"
              >
                {rolePrompt.kind === "service" ? "Service Server" : "Action Server"}
              </button>
              <button
                type="button"
                onClick={() => {
                  connectNodeAndChannel(
                    rolePrompt.nodeId,
                    rolePrompt.channelId,
                    rolePrompt.kind === "service" ? "srv_client" : "action_client"
                  );
                  setRolePrompt(null);
                }}
                className="bl-btn flex-1"
              >
                {rolePrompt.kind === "service" ? "Service Client" : "Action Client"}
              </button>
            </div>
            <button
              type="button"
              onClick={() => setRolePrompt(null)}
              className="mt-2 w-full py-0.5 text-[10.5px] text-[var(--bl-text-muted)] hover:text-[var(--bl-text-hi)]"
            >
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

const NO_IDS = new Set<string>();

function markReadOnly(n: AnyFlowNode): AnyFlowNode {
  if (n.type === "packageGroup") return { ...n, data: { ...n.data, readOnly: true } };
  if (n.type === "rosNode") return { ...n, data: { ...n.data, live: true } };
  return n;
}
const noop = () => {};

/** F6.3: read-only rqt_graph-like view of the whole running graph, laid out by ELK. */
function LiveGraphView({
  graph,
  hideInternals,
  name,
  dark,
}: {
  graph: LiveGraph;
  hideInternals: boolean;
  name: string;
  dark: boolean;
}) {
  const rf = useReactFlow();
  const liveProject = useMemo(
    () =>
      liveGraphToProject(graph, hideInternals, {
        name,
        workspacePath: "",
        rosDistro: "jazzy",
        schemaVersion: 0,
      }),
    [graph, hideInternals, name]
  );
  const shape = liveShapeKey(liveProject);
  const latest = useRef(liveProject);
  latest.current = liveProject;
  const [positions, setPositions] = useState<Project["canvas"]["positions"]>({});

  // Re-layout only when nodes/ports/channels change, not on every poll.
  useEffect(() => {
    let cancelled = false;
    void computeAutoLayout(latest.current).then((pos) => {
      if (cancelled) return;
      setPositions(pos);
      requestAnimationFrame(() => void rf.fitView({ padding: 0.2, duration: 200 }));
    });
    return () => {
      cancelled = true;
    };
  }, [shape, rf]);

  const { nodes, edges } = useMemo(() => {
    const built = buildFlowElements(
      { ...liveProject, canvas: { ...liveProject.canvas, positions } },
      [],
      noop,
      noop,
      {},
      {},
      NO_IDS,
      NO_IDS,
      NO_IDS
    );
    return { nodes: built.nodes.map((n) => markReadOnly({ ...n, draggable: false })), edges: built.edges };
  }, [liveProject, positions]);

  if (liveProject.packages.length === 0) {
    return (
      <div className="flex h-full items-center justify-center font-mono text-[11px] text-[var(--bl-text-dim)]">
        No running nodes found on this ROS_DOMAIN_ID.
      </div>
    );
  }

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      colorMode={dark ? "dark" : "light"}
      nodesConnectable={false}
      elementsSelectable={false}
      deleteKeyCode={null}
      panOnScroll
      fitView
    >
      <Background variant={BackgroundVariant.Dots} gap={20} size={1} color={dark ? "#2a2a2a" : "#c5c5c5"} />
      <Controls showInteractive={false} />
    </ReactFlow>
  );
}

export function GraphCanvas(props: {
  searchOpen: boolean;
  onCloseSearch: () => void;
}) {
  return (
    <ReactFlowProvider>
      <GraphCanvasInner {...props} />
    </ReactFlowProvider>
  );
}
