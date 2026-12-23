import { describe, expect, it } from "vitest";
import type { Port, Project } from "../bindings";
import {
  channelColorForType,
  channelKindLabel,
  socketShapeClass,
} from "./channelColors";
import {
  computeAutoLayout,
  estimateNodeHeight,
  ROS_NODE_BASE_HEIGHT,
} from "./layout";

describe("canvas helpers (Blender socket palette & ELK auto-layout)", () => {
  it("maps known ROS 2 message packages to Blender std_node_socket_colors and hashes custom packages deterministically", () => {
    expect(channelColorForType("std_msgs/msg/String")).toBe("#70b2ff");
    expect(channelColorForType("geometry_msgs/msg/Twist")).toBe("#6363c7");
    expect(channelColorForType("sensor_msgs/msg/LaserScan")).toBe("#00d6a3");
    expect(channelColorForType("")).toBe("#a1a1a1");

    const customA = channelColorForType("my_robot_interfaces/msg/Telemetry");
    const customB = channelColorForType("my_robot_interfaces/srv/Calibrate");
    expect(customA).toMatch(/^hsl\(\d+, 48%, 58%\)$/);
    expect(customA).toBe(customB);

    expect(channelKindLabel("topic")).toBe("TOPIC");
    expect(channelKindLabel("service")).toBe("SRV");
    expect(channelKindLabel("action")).toBe("ACT");

    expect(socketShapeClass("topic")).toContain("rounded-full");
    expect(socketShapeClass("service")).toContain("rotate-45");
    expect(socketShapeClass("action")).toContain("rounded-[2px]");
  });

  it("estimates node card height accurately for empty and multi-socket port lists", () => {
    expect(estimateNodeHeight(0)).toBe(ROS_NODE_BASE_HEIGHT);
    expect(estimateNodeHeight([])).toBe(ROS_NODE_BASE_HEIGHT);
    expect(estimateNodeHeight(4)).toBeGreaterThan(ROS_NODE_BASE_HEIGHT);

    const ports: Port[] = [
      {
        id: "p1",
        kind: "pub",
        channelId: "c1",
        qos: { preset: "default" },
        origin: "ui",
      },
      {
        id: "p2",
        kind: "sub",
        channelId: "c2",
        qos: { preset: "default" },
        origin: "ui",
      },
      {
        id: "p3",
        kind: "srv_server",
        channelId: "c3",
        qos: { preset: "services_default" },
        origin: "ui",
      },
    ];
    expect(estimateNodeHeight(ports)).toBe(92 + 3 * 22);
  });

  it("computes deterministic ELK hierarchical coordinates for packages, child nodes, and channels", async () => {
    const project: Project = {
      schemaVersion: 1,
      name: "layout_test",
      workspacePath: "/tmp/layout_test",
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
          id: "pkg-pub",
          name: "pub_pkg",
          lang: "python",
          version: "0.1.0",
          description: "",
          maintainer: { name: "Dev", email: "dev@example.com" },
          license: "Apache-2.0",
          nodes: [
            {
              id: "node-pub",
              name: "talker",
              executable: "talker",
              className: "Talker",
              namespace: "",
              ownership: "generated",
              ports: [
                {
                  id: "pt-pub",
                  kind: "pub",
                  channelId: "ch-1",
                  qos: { preset: "default" },
                  origin: "ui",
                },
              ],
              params: [],
              timers: [],
            },
          ],
          launchFiles: [],
          extraDeps: [],
        },
        {
          id: "pkg-sub",
          name: "sub_pkg",
          lang: "cpp",
          version: "0.1.0",
          description: "",
          maintainer: { name: "Dev", email: "dev@example.com" },
          license: "Apache-2.0",
          nodes: [
            {
              id: "node-sub",
              name: "listener",
              executable: "listener",
              className: "Listener",
              namespace: "",
              ownership: "generated",
              ports: [
                {
                  id: "pt-sub",
                  kind: "sub",
                  channelId: "ch-1",
                  qos: { preset: "default" },
                  origin: "ui",
                },
              ],
              params: [],
              timers: [],
            },
          ],
          launchFiles: [],
          extraDeps: [],
        },
      ],
      canvas: {
        positions: {},
        viewport: { x: 0, y: 0, zoom: 1 },
      },
      generatedFileHashes: {},
    };

    const positions = await computeAutoLayout(project);
    expect(Object.keys(positions).sort()).toEqual([
      "ch-1",
      "node-pub",
      "node-sub",
      "pkg-pub",
      "pkg-sub",
    ]);
    expect(positions["pkg-pub"].x!).toBeLessThan(positions["ch-1"].x!);
    expect(positions["ch-1"].x!).toBeLessThan(positions["pkg-sub"].x!);
  });
});
