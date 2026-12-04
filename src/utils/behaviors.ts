import type {
  Behavior,
  InterfaceDefinition,
  InterfaceField,
  PortKind,
} from "../bindings";

export type BehaviorHostKind = "sub" | "timer" | "srv_server" | "action_server";

export interface BehaviorTemplateOption {
  template: Behavior["template"];
  label: string;
  description: string;
}

export interface LeafField {
  path: string;
  fieldType: string;
  defaultValue?: string | null;
}

export function isBehaviorHostPortKind(kind: PortKind): kind is "sub" | "srv_server" | "action_server" {
  return kind === "sub" || kind === "srv_server" || kind === "action_server";
}

export function allowedBehaviorTemplates(host: BehaviorHostKind): BehaviorTemplateOption[] {
  switch (host) {
    case "sub":
      return [
        {
          template: "log_message",
          label: "Log Message",
          description: "Log the incoming message (or selected fields) at a chosen level",
        },
        {
          template: "republish",
          label: "Republish",
          description: "Forward message to a publisher on this node (optional Hz throttle)",
        },
        {
          template: "field_math",
          label: "Field Math",
          description: "Compute out.field = expr(in.fields) and publish",
        },
        {
          template: "threshold",
          label: "Threshold",
          description: "Compare in.field <op> value and publish a Bool",
        },
      ];
    case "timer":
      return [
        {
          template: "publish_constant",
          label: "Publish Constant",
          description: "Publish a message populated from constant field values",
        },
        {
          template: "waveform",
          label: "Counter / Sine / Ramp",
          description: "Drive a numeric field with a counter, sine wave, or ramp",
        },
      ];
    case "srv_server":
      return [
        {
          template: "echo_service",
          label: "Echo Service",
          description: "Fill response fields from constants (or success=true for Trigger/SetBool)",
        },
      ];
    case "action_server":
      return [
        {
          template: "fake_action",
          label: "Fake Action",
          description: "Sleep N steps, publish progress feedback if supported, and succeed",
        },
      ];
  }
}

export function defaultBehaviorForTemplate(
  template: Behavior["template"],
  defaultPubPortId = ""
): Behavior {
  switch (template) {
    case "log_message":
      return { template: "log_message", level: "info", fields: [] };
    case "republish":
      return { template: "republish", target_port_id: defaultPubPortId, throttle_hz: null };
    case "publish_constant":
      return { template: "publish_constant", target_port_id: defaultPubPortId, fields: {} };
    case "waveform":
      return {
        template: "waveform",
        target_port_id: defaultPubPortId,
        field: "data",
        mode: "counter",
        amplitude: 1.0,
        frequency_hz: 1.0,
        step: 1.0,
      };
    case "field_math":
      return {
        template: "field_math",
        target_port_id: defaultPubPortId,
        output_field: "data",
        expression: "data",
      };
    case "threshold":
      return {
        template: "threshold",
        target_port_id: defaultPubPortId,
        input_field: "data",
        operator: "gt",
        value: 0.0,
      };
    case "echo_service":
      return { template: "echo_service", fields: {} };
    case "fake_action":
      return { template: "fake_action", steps: 5, step_delay_ms: 200 };
  }
}

export function behaviorLabel(behavior?: Behavior | null): string | null {
  if (!behavior) return null;
  switch (behavior.template) {
    case "log_message":
      return `Log (${behavior.level})`;
    case "republish":
      return behavior.throttle_hz ? `Repub ${behavior.throttle_hz}Hz` : "Republish";
    case "publish_constant":
      return "Const Pub";
    case "waveform":
      return `Wave (${behavior.mode})`;
    case "field_math":
      return "Field Math";
    case "threshold":
      return "Threshold";
    case "echo_service":
      return "Echo Srv";
    case "fake_action":
      return `Fake (${behavior.steps}x)`;
  }
}

/** Flattens a nested `InterfaceField[]` tree into dot-separated leaf field paths. */
export function flattenInterfaceFields(
  fields: InterfaceField[],
  prefix = ""
): LeafField[] {
  const result: LeafField[] = [];
  for (const field of fields) {
    const path = prefix ? `${prefix}.${field.name}` : field.name;
    const children = field.children ?? [];
    if (children.length > 0) {
      result.push(...flattenInterfaceFields(children, path));
    } else {
      result.push({
        path,
        fieldType: field.fieldType,
        defaultValue: field.defaultValue ?? null,
      });
    }
  }
  return result;
}

/** Parses one section of `ros2 interface show` raw text into nested `InterfaceField[]`. */
function parseRawSection(sectionText: string): InterfaceField[] {
  const roots: InterfaceField[] = [];
  const stack: Array<{ indent: number; node: InterfaceField }> = [];

  const flushTo = (targetIndent: number) => {
    while (stack.length > 0 && stack[stack.length - 1].indent >= targetIndent) {
      const popped = stack.pop()!;
      if (stack.length > 0) {
        const parent = stack[stack.length - 1].node;
        parent.children = [...(parent.children ?? []), popped.node];
      } else {
        roots.push(popped.node);
      }
    }
  };

  for (const line of sectionText.split(/\r?\n/)) {
    const withoutComment = line.split("#")[0] ?? "";
    const trimmed = withoutComment.trim();
    if (!trimmed || trimmed === "---" || trimmed.includes("=")) continue;
    const indentMatch = withoutComment.match(/^[ \t]*/);
    const indent = indentMatch ? indentMatch[0].length : 0;
    const parts = trimmed.split(/\s+/);
    if (parts.length < 2) continue;
    const [fieldType, name, ...rest] = parts;
    flushTo(indent);
    stack.push({
      indent,
      node: {
        name,
        fieldType,
        defaultValue: rest.length > 0 ? rest.join(" ") : null,
        children: [],
      },
    });
  }
  flushTo(0);
  return roots;
}

const FALLBACK_FIELDS: Record<string, LeafField[]> = {
  "std_msgs/msg/String": [{ path: "data", fieldType: "string" }],
  "std_msgs/msg/Bool": [{ path: "data", fieldType: "bool" }],
  "std_msgs/msg/Int32": [{ path: "data", fieldType: "int32" }],
  "std_msgs/msg/Int64": [{ path: "data", fieldType: "int64" }],
  "std_msgs/msg/Float32": [{ path: "data", fieldType: "float32" }],
  "std_msgs/msg/Float64": [{ path: "data", fieldType: "float64" }],
  "geometry_msgs/msg/Twist": [
    { path: "linear.x", fieldType: "float64" },
    { path: "linear.y", fieldType: "float64" },
    { path: "linear.z", fieldType: "float64" },
    { path: "angular.x", fieldType: "float64" },
    { path: "angular.y", fieldType: "float64" },
    { path: "angular.z", fieldType: "float64" },
  ],
  "std_srvs/srv/Trigger": [
    { path: "success", fieldType: "bool" },
    { path: "message", fieldType: "string" },
  ],
  "std_srvs/srv/SetBool": [
    { path: "success", fieldType: "bool" },
    { path: "message", fieldType: "string" },
  ],
  "example_interfaces/srv/AddTwoInts": [{ path: "sum", fieldType: "int64" }],
};

/**
 * Extracts leaf fields for a message or service response from a loaded `InterfaceDefinition`,
 * falling back to common ROS 2 types when ROS is offline.
 */
export function extractDefinitionFields(
  interfaceType: string | undefined,
  def: InterfaceDefinition | null | undefined,
  section: "message" | "service_response" = "message"
): LeafField[] {
  if (def) {
    if (section === "service_response") {
      const sections = def.raw.split(/^\s*---\s*$/m);
      if (sections.length >= 2) {
        const respFields = flattenInterfaceFields(parseRawSection(sections[1]));
        if (respFields.length > 0) return respFields;
      }
    }
    const flat = flattenInterfaceFields(def.fields);
    if (flat.length > 0) return flat;
  }
  if (interfaceType && FALLBACK_FIELDS[interfaceType]) {
    return FALLBACK_FIELDS[interfaceType];
  }
  return [];
}
