import { describe, expect, it } from "vitest";
import type { LiveGraph, LiveNode, Project } from "../bindings";
import { buildLiveOverlay, isInternalName, liveGraphToProject, nodeFullName } from "./liveGraph";

function liveNode(name: string, extra: Partial<LiveNode> = {}): LiveNode {
  return {
    name,
    publishers: [],
    subscribers: [],
    serviceServers: [],
    serviceClients: [],
    actionServers: [],
    actionClients: [],
    ...extra,
  };
}

const graph: LiveGraph = {
  nodes: [
    liveNode("/talker", {
      publishers: [
        { name: "/chatter", type: "std_msgs/msg/String" },
        { name: "/rosout", type: "rcl_interfaces/msg/Log" },
      ],
      serviceServers: [{ name: "/talker/get_parameters", type: "rcl_interfaces/srv/GetParameters" }],
    }),
    liveNode("/ghost_cam", { publishers: [{ name: "/image", type: "sensor_msgs/msg/Image" }] }),
    liveNode("/chatter_spy", { subscribers: [{ name: "/chatter", type: "std_msgs/msg/String" }] }),
    liveNode("/_ros2cli_daemon_0"),
  ],
  channels: [{ name: "/chatter", kind: "topic", types: ["std_msgs/msg/String"] }],
  polledAtMs: 1,
  durationMs: 5,
  errors: [],
};

const project: Project = {
  schemaVersion: 1,
  name: "demo",
  workspacePath: "/ws",
  rosDistro: "jazzy",
  channels: [{ id: "c1", kind: "topic", name: "chatter", type: "std_msgs/msg/String" }],
  packages: [
    {
      id: "pkg",
      name: "demo",
      lang: "python",
      version: "0.0.0",
      description: "",
      maintainer: { name: "", email: "" },
      license: "",
      launchFiles: [],
      extraDeps: [],
      nodes: ["talker", "listener"].map((name) => ({
        id: `n-${name}`,
        name,
        executable: name,
        className: "",
        namespace: "",
        ownership: "generated" as const,
        ports: [],
        params: [],
        timers: [],
      })),
    },
  ],
  canvas: { positions: { pkg: { x: 40, y: 60 }, c1: { x: 500, y: 80 } }, viewport: { x: 0, y: 0, zoom: 1 } },
};

describe("live graph overlay (F6.2/F6.3)", () => {
  it("classifies internal names", () => {
    expect(isInternalName("/rosout")).toBe(true);
    expect(isInternalName("/parameter_events")).toBe(true);
    expect(isInternalName("/fib/_action/status")).toBe(true);
    expect(isInternalName("/talker/set_parameters")).toBe(true);
    expect(isInternalName("/chatter")).toBe(false);
    expect(nodeFullName({ name: "cam", namespace: "/robot/" })).toBe("/robot/cam");
  });

  it("marks designed nodes running/stopped and adds ghosts wired to designed channels", () => {
    const o = buildLiveOverlay(project, graph, true);
    expect(o.nodeStates.get("n-talker")).toBe("running");
    expect(o.nodeStates.get("n-listener")).toBe("stopped");

    const ghostPkg = o.project.packages.find((p) => p.id === "ghost:pkg");
    expect(ghostPkg?.nodes.map((n) => n.name).sort()).toEqual(["chatter_spy", "ghost_cam"]);
    const spy = ghostPkg!.nodes.find((n) => n.name === "chatter_spy")!;
    // Live /chatter matches the designed relative "chatter" channel.
    expect(spy.ports[0].channelId).toBe("c1");
    const ghostChannels = o.project.channels.filter((c) => o.ghostIds.has(c.id));
    expect(ghostChannels.map((c) => c.name)).toEqual(["/image"]);
    // Ghosts are placed right of the designed content, and the original project is untouched.
    expect(o.project.canvas.positions["ghost:pkg"].x).toBeGreaterThan(500);
    expect(project.packages).toHaveLength(1);
  });

  it("returns the project unchanged when everything running is designed", () => {
    const o = buildLiveOverlay(project, { ...graph, nodes: [graph.nodes[0]] }, true);
    expect(o.project).toBe(project);
    expect(o.ghostIds.size).toBe(0);
  });

  it("builds a read-only live project, honouring hide internals", () => {
    const base = { name: "x", workspacePath: "", rosDistro: "jazzy", schemaVersion: 0 };
    const hidden = liveGraphToProject(graph, true, base);
    const nodes = (p: Project) => p.packages.flatMap((pkg) => pkg.nodes);
    expect(nodes(hidden)).toHaveLength(3); // daemon node dropped
    const talker = nodes(hidden).find((n) => n.name === "talker")!;
    expect(talker.ports.map((p) => p.kind)).toEqual(["pub"]);
    // Publisher and subscriber of /chatter share one channel.
    expect(hidden.channels.filter((c) => c.name === "/chatter")).toHaveLength(1);

    const shown = liveGraphToProject(graph, false, base);
    expect(nodes(shown).find((n) => n.name === "talker")!.ports).toHaveLength(3);
  });
});
