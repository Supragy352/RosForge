import { describe, expect, it } from "vitest";
import type { InterfaceDefinition } from "../bindings";
import {
  allowedBehaviorTemplates,
  behaviorLabel,
  defaultBehaviorForTemplate,
  extractDefinitionFields,
  flattenInterfaceFields,
} from "./behaviors";

describe("M3 behavior helpers", () => {
  it("lists the exact spec templates per host kind", () => {
    expect(allowedBehaviorTemplates("sub").map((t) => t.template)).toEqual([
      "log_message",
      "republish",
      "field_math",
      "threshold",
    ]);
    expect(allowedBehaviorTemplates("timer").map((t) => t.template)).toEqual([
      "publish_constant",
      "waveform",
    ]);
    expect(allowedBehaviorTemplates("srv_server").map((t) => t.template)).toEqual([
      "echo_service",
    ]);
    expect(allowedBehaviorTemplates("action_server").map((t) => t.template)).toEqual([
      "fake_action",
    ]);
  });

  it("flattens nested ROS interface fields into dot-separated leaf paths", () => {
    const flat = flattenInterfaceFields([
      {
        name: "linear",
        fieldType: "geometry_msgs/Vector3",
        children: [
          { name: "x", fieldType: "float64", children: [] },
          { name: "y", fieldType: "float64", children: [] },
        ],
      },
      { name: "flag", fieldType: "bool", children: [] },
    ]);
    expect(flat.map((f) => `${f.path}:${f.fieldType}`)).toEqual([
      "linear.x:float64",
      "linear.y:float64",
      "flag:bool",
    ]);
  });

  it("extracts only response fields after --- for service_response section", () => {
    const def: InterfaceDefinition = {
      interfaceType: "example_interfaces/srv/AddTwoInts",
      raw: "int64 a\nint64 b\n---\nint64 sum\n",
      fields: [
        { name: "a", fieldType: "int64", children: [] },
        { name: "b", fieldType: "int64", children: [] },
        { name: "sum", fieldType: "int64", children: [] },
      ],
    };
    const resp = extractDefinitionFields(
      "example_interfaces/srv/AddTwoInts",
      def,
      "service_response"
    );
    expect(resp).toEqual([{ path: "sum", fieldType: "int64", defaultValue: null }]);
  });

  it("provides sensible defaults and compact labels for all templates", () => {
    const wf = defaultBehaviorForTemplate("waveform", "pub-1");
    expect(wf).toEqual({
      template: "waveform",
      target_port_id: "pub-1",
      field: "data",
      mode: "counter",
      amplitude: 1.0,
      frequency_hz: 1.0,
      step: 1.0,
    });
    expect(behaviorLabel(wf)).toBe("Wave (counter)");
    expect(behaviorLabel(defaultBehaviorForTemplate("fake_action"))).toBe("Fake (5x)");
  });
});
