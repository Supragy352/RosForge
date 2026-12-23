import ELK from "elkjs/lib/elk.bundled.js";
import type { CanvasPosition, Port, Project } from "../bindings";

let elkInstance: InstanceType<typeof ELK> | null = null;
function getElk() {
  if (!elkInstance) {
    elkInstance = new ELK();
  }
  return elkInstance;
}

export const PKG_PAD_LEFT = 22;
export const PKG_PAD_RIGHT = 22;
export const PKG_PAD_TOP = 46;
export const PKG_PAD_BOTTOM = 26;

export const PACKAGE_MIN_WIDTH = 296;
export const PACKAGE_MIN_HEIGHT = 196;
export const ROS_NODE_WIDTH = 236;
export const ROS_NODE_BASE_HEIGHT = 116;
export const CHANNEL_NODE_WIDTH = 208;
export const CHANNEL_NODE_HEIGHT = 56;

export function estimateNodeHeight(portsOrCount: Port[] | number): number {
  if (typeof portsOrCount === "number") {
    return Math.max(ROS_NODE_BASE_HEIGHT, 96 + portsOrCount * 24);
  }
  if (portsOrCount.length === 0) {
    return ROS_NODE_BASE_HEIGHT;
  }
  // Header (26) + virtual extension row (22) + per-socket rows (22 each) + params/timers block (36) + buffer
  return Math.max(ROS_NODE_BASE_HEIGHT, 92 + portsOrCount.length * 22);
}

/**
 * Computes deterministic left-to-right hierarchical coordinates for packages, nodes,
 * and channels using elkjs (F1.10).
 */
export async function computeAutoLayout(
  project: Project
): Promise<Record<string, CanvasPosition>> {
  const pkgChildren = project.packages.map((pkg) => ({
    id: pkg.id,
    layoutOptions: {
      "elk.padding": `[top=${PKG_PAD_TOP},left=${PKG_PAD_LEFT},bottom=${PKG_PAD_BOTTOM},right=${PKG_PAD_RIGHT}]`,
      "elk.algorithm": "layered",
      "elk.direction": "DOWN",
      "elk.spacing.nodeNode": "24",
    },
    children: pkg.nodes.map((node) => ({
      id: node.id,
      width: ROS_NODE_WIDTH,
      height: estimateNodeHeight(node.ports),
    })),
    ...(pkg.nodes.length === 0
      ? { width: PACKAGE_MIN_WIDTH, height: PACKAGE_MIN_HEIGHT }
      : {}),
  }));

  const channelChildren = project.channels.map((ch) => ({
    id: ch.id,
    width: CHANNEL_NODE_WIDTH,
    height: CHANNEL_NODE_HEIGHT,
  }));

  const edges: Array<{ id: string; sources: string[]; targets: string[] }> = [];
  for (const pkg of project.packages) {
    for (const node of pkg.nodes) {
      for (const port of node.ports) {
        const isOutgoing =
          port.kind === "pub" ||
          port.kind === "srv_client" ||
          port.kind === "action_client";
        edges.push({
          id: `e-${port.id}`,
          sources: [isOutgoing ? node.id : port.channelId],
          targets: [isOutgoing ? port.channelId : node.id],
        });
      }
    }
  }

  const graph = {
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "RIGHT",
      "elk.hierarchyHandling": "INCLUDE_CHILDREN",
      "elk.spacing.nodeNode": "40",
      "elk.layered.spacing.nodeNodeBetweenLayers": "104",
    },
    children: [...pkgChildren, ...channelChildren],
    edges,
  };

  const laidOut = await getElk().layout(graph);
  const positions: Record<string, CanvasPosition> = {};

  for (const child of laidOut.children ?? []) {
    positions[child.id] = {
      x: Math.round(child.x ?? 0),
      y: Math.round(child.y ?? 0),
    };
    for (const grandChild of child.children ?? []) {
      positions[grandChild.id] = {
        x: Math.round(grandChild.x ?? 20),
        y: Math.round(grandChild.y ?? 44),
      };
    }
  }

  return positions;
}
