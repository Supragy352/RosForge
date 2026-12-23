/*
 * ROS 2 interface package socket colors derived directly from Blender's
 * `std_node_socket_colors` table in `source/blender/editors/space_node/drawnode.cc`.
 */
const KNOWN_PACKAGE_COLORS: Record<string, string> = {
  std_msgs: "#70b2ff", // SOCK_STRING  {0.44, 0.70, 1.00}
  geometry_msgs: "#6363c7", // SOCK_VECTOR  {0.39, 0.39, 0.78}
  sensor_msgs: "#00d6a3", // SOCK_GEOMETRY {0.00, 0.84, 0.64}
  nav_msgs: "#ed9e5c", // SOCK_OBJECT  {0.93, 0.62, 0.36}
  std_srvs: "#cca6d6", // SOCK_BOOLEAN {0.80, 0.65, 0.84}
  example_interfaces: "#c7c729", // SOCK_RGBA    {0.78, 0.78, 0.16}
  action_tutorials_interfaces: "#63c763", // SOCK_SHADER  {0.39, 0.78, 0.39}
};

/**
 * Returns a stable Blender-palette socket color per ROS interface package (F1.9).
 * Noodles and socket pins share this color so dataflow types read at a glance.
 */
export function channelColorForType(interfaceType: string): string {
  const pkg = interfaceType.split("/")[0]?.trim() || "";
  if (!pkg) return "#a1a1a1"; // SOCK_FLOAT neutral gray
  if (KNOWN_PACKAGE_COLORS[pkg]) {
    return KNOWN_PACKAGE_COLORS[pkg];
  }
  let hash = 0;
  for (let i = 0; i < pkg.length; i++) {
    hash = (hash * 31 + pkg.charCodeAt(i)) >>> 0;
  }
  const hue = hash % 360;
  return `hsl(${hue}, 48%, 58%)`;
}

export function channelKindLabel(kind: "topic" | "service" | "action"): string {
  switch (kind) {
    case "topic":
      return "TOPIC";
    case "service":
      return "SRV";
    case "action":
      return "ACT";
  }
}

/**
 * Blender socket shape class per channel/port kind:
 * - Topics: circular data socket (`rounded-full`)
 * - Services: diamond field socket (`rotate-45 rounded-[1.5px]`)
 * - Actions: square grid/bundle socket (`rounded-[2px]`)
 */
export function socketShapeClass(kind: "topic" | "service" | "action"): string {
  switch (kind) {
    case "topic":
      return "!rounded-full";
    case "service":
      return "!rounded-[1.5px] rotate-45";
    case "action":
      return "!rounded-[2px]";
  }
}
