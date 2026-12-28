import type {
  ChannelKind,
  LiveEndpoint,
  LiveGraph,
  LiveNode,
  Package,
  Port,
  PortKind,
  Project,
  RosChannel,
  RosNode,
} from "../bindings";
import {
  CHANNEL_NODE_WIDTH,
  PACKAGE_MIN_WIDTH,
  PKG_PAD_LEFT,
  PKG_PAD_RIGHT,
  PKG_PAD_TOP,
  ROS_NODE_WIDTH,
  estimateNodeHeight,
} from "./layout";

export type LiveNodeState = "running" | "stopped";

const PARAM_SERVICES = [
  "describe_parameters",
  "get_parameter_types",
  "get_parameters",
  "list_parameters",
  "set_parameters",
  "set_parameters_atomically",
  "get_type_description",
];

/** F6.2 "hide internals": infrastructure topics/services every node carries. */
export function isInternalName(name: string): boolean {
  if (name === "/parameter_events" || name === "/rosout") return true;
  if (name.includes("/_action/")) return true;
  const last = name.slice(name.lastIndexOf("/") + 1);
  return PARAM_SERVICES.includes(last);
}

export function nodeFullName(node: Pick<RosNode, "name" | "namespace">): string {
  const ns = node.namespace.trim().replace(/^\/+|\/+$/g, "");
  return ns ? `/${ns}/${node.name}` : `/${node.name}`;
}

/** shortcut: resolves relative names against the root namespace only; node namespaces / remaps are ignored. */
export function channelFullName(name: string): string {
  return name.startsWith("/") ? name : `/${name.replace(/^~\//, "")}`;
}

const ENDPOINT_KINDS: Array<[keyof LiveNode, PortKind, ChannelKind]> = [
  ["publishers", "pub", "topic"],
  ["subscribers", "sub", "topic"],
  ["serviceServers", "srv_server", "service"],
  ["serviceClients", "srv_client", "service"],
  ["actionServers", "action_server", "action"],
  ["actionClients", "action_client", "action"],
];

function liveEndpoints(node: LiveNode, hideInternals: boolean) {
  const out: Array<{ ep: LiveEndpoint; portKind: PortKind; kind: ChannelKind }> = [];
  for (const [field, portKind, kind] of ENDPOINT_KINDS) {
    for (const ep of node[field] as LiveEndpoint[]) {
      if (hideInternals && isInternalName(ep.name)) continue;
      out.push({ ep, portKind, kind });
    }
  }
  return out;
}

function hiddenNode(name: string): boolean {
  // ros2cli helper nodes and launch's own node.
  return /\/(_ros2cli_|launch_ros_)/.test(name);
}

function splitName(full: string): { name: string; namespace: string } {
  const i = full.lastIndexOf("/");
  return { name: full.slice(i + 1), namespace: i > 0 ? full.slice(0, i) : "" };
}

function makeRosNode(id: string, live: LiveNode, ports: Port[]): RosNode {
  const { name, namespace } = splitName(live.name);
  return {
    id,
    name,
    executable: "",
    className: "",
    namespace,
    ownership: "handwritten",
    ports,
    params: [],
    timers: [],
  };
}

function makePackage(id: string, name: string, nodes: RosNode[]): Package {
  return {
    id,
    name,
    lang: "cpp",
    version: "",
    description: "",
    maintainer: { name: "", email: "" },
    license: "",
    nodes,
    launchFiles: [],
    extraDeps: [],
  };
}

/**
 * Builds RosNode/RosChannel objects for live nodes. `resolveChannel` may map a
 * live channel to an existing (designed) channel id; otherwise a new one is made.
 */
function buildLiveNodes(
  liveNodes: LiveNode[],
  graph: LiveGraph,
  hideInternals: boolean,
  prefix: string,
  resolveChannel: (fullName: string, kind: ChannelKind) => string | undefined
): { nodes: RosNode[]; channels: RosChannel[] } {
  const channels = new Map<string, RosChannel>();
  const typesByName = new Map(graph.channels.map((c) => [`${c.kind}:${c.name}`, c.types]));
  const channelId = (name: string, kind: ChannelKind, type: string) => {
    const existing = resolveChannel(name, kind);
    if (existing) return existing;
    const id = `${prefix}c:${kind}:${name}`;
    if (!channels.has(id)) {
      const listed = typesByName.get(`${kind}:${name}`);
      channels.set(id, { id, kind, name, type: listed?.[0] ?? type });
    }
    return id;
  };

  const nodes = liveNodes.map((live) => {
    const nodeId = `${prefix}n:${live.name}`;
    const ports: Port[] = liveEndpoints(live, hideInternals).map(({ ep, portKind, kind }) => ({
      id: `${nodeId}|${portKind}|${ep.name}`,
      kind: portKind,
      channelId: channelId(ep.name, kind, ep.type),
      qos: { preset: "default" },
      origin: "ui",
    }));
    return makeRosNode(nodeId, live, ports);
  });
  return { nodes, channels: [...channels.values()] };
}

/** F6.3: the whole running graph as a read-only Project (rqt_graph-like). */
export function liveGraphToProject(
  graph: LiveGraph,
  hideInternals: boolean,
  base: Pick<Project, "name" | "workspacePath" | "rosDistro" | "schemaVersion">
): Project {
  const liveNodes = graph.nodes.filter((n) => !hiddenNode(n.name));
  const { nodes, channels } = buildLiveNodes(liveNodes, graph, hideInternals, "live:", () => undefined);
  return {
    ...base,
    // One container per node (labelled by namespace) so ELK can put topics between nodes.
    packages: nodes.map((n) => makePackage(`live:pkg:${n.id}`, n.namespace || "/", [n])),
    channels,
    canvas: { positions: {}, viewport: { x: 0, y: 0, zoom: 1 } },
  };
}

export type LiveOverlay = {
  /** Designed project plus a ghost package and ghost channels, with ghost positions filled in. */
  project: Project;
  nodeStates: Map<string, LiveNodeState>;
  ghostIds: Set<string>;
};

/** F6.2: marks designed nodes running/stopped and adds running-but-undesigned ghosts. */
export function buildLiveOverlay(
  project: Project,
  graph: LiveGraph,
  hideInternals: boolean
): LiveOverlay {
  const liveNames = new Set(graph.nodes.map((n) => n.name));
  const nodeStates = new Map<string, LiveNodeState>();
  const designedNames = new Set<string>();
  for (const pkg of project.packages) {
    for (const node of pkg.nodes) {
      const full = nodeFullName(node);
      designedNames.add(full);
      nodeStates.set(node.id, liveNames.has(full) ? "running" : "stopped");
    }
  }

  const designedChannels = new Map(
    project.channels.map((c) => [`${c.kind}:${channelFullName(c.name)}`, c.id])
  );
  const ghostLive = graph.nodes.filter((n) => !designedNames.has(n.name) && !hiddenNode(n.name));
  const { nodes, channels } = buildLiveNodes(ghostLive, graph, hideInternals, "ghost:", (name, kind) =>
    designedChannels.get(`${kind}:${name}`)
  );

  const ghostIds = new Set<string>([...nodes.map((n) => n.id), ...channels.map((c) => c.id)]);
  if (nodes.length === 0 && channels.length === 0) {
    return { project, nodeStates, ghostIds };
  }

  // Auto-place ghosts in a column right of everything designed.
  const pos = project.canvas.positions;
  let maxX = 0;
  let minY = Infinity;
  for (const pkg of project.packages) {
    const p = pos[pkg.id] ?? { x: 40, y: 60 };
    const inner = Math.max(
      PACKAGE_MIN_WIDTH,
      ...pkg.nodes.map((n) => (pos[n.id]?.x ?? PKG_PAD_LEFT) + ROS_NODE_WIDTH + PKG_PAD_RIGHT)
    );
    maxX = Math.max(maxX, (p.x ?? 40) + inner);
    minY = Math.min(minY, p.y ?? 60);
  }
  for (const ch of project.channels) {
    const p = pos[ch.id];
    if (p) {
      maxX = Math.max(maxX, (p.x ?? 0) + CHANNEL_NODE_WIDTH);
      minY = Math.min(minY, p.y ?? 60);
    }
  }
  if (!Number.isFinite(minY)) minY = 60;

  const ghostPositions: Project["canvas"]["positions"] = {};
  const pkgX = maxX + 160;
  ghostPositions["ghost:pkg"] = { x: pkgX, y: minY };
  let y = PKG_PAD_TOP;
  for (const n of nodes) {
    ghostPositions[n.id] = { x: PKG_PAD_LEFT, y };
    y += estimateNodeHeight(n.ports) + 24;
  }
  const chX = pkgX + (nodes.length ? ROS_NODE_WIDTH + PKG_PAD_LEFT + PKG_PAD_RIGHT + 140 : 0);
  channels.forEach((c, i) => {
    ghostPositions[c.id] = { x: chX, y: minY + i * 76 };
  });
  if (nodes.length) ghostIds.add("ghost:pkg");

  return {
    project: {
      ...project,
      packages: nodes.length
        ? [...project.packages, makePackage("ghost:pkg", "running · not in project", nodes)]
        : project.packages,
      channels: [...project.channels, ...channels],
      canvas: { ...project.canvas, positions: { ...pos, ...ghostPositions } },
    },
    nodeStates,
    ghostIds,
  };
}

/** Stable key of the live graph's shape, to re-run ELK only when it changes. */
export function liveShapeKey(project: Project): string {
  return [
    ...project.packages.flatMap((p) => p.nodes.map((n) => `${n.id}[${n.ports.map((pt) => pt.id).join(",")}]`)),
    ...project.channels.map((c) => c.id),
  ].join(";");
}
