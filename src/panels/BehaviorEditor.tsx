import { useEffect, useMemo, useState } from "react";
import { Cpu, Plus, Trash2 } from "lucide-react";
import type {
  Behavior,
  LogLevel,
  Port,
  RosChannel,
  RosNode,
  ThresholdOp,
  WaveformMode,
} from "../bindings";
import { useProjectStore } from "../store/useProjectStore";
import {
  allowedBehaviorTemplates,
  defaultBehaviorForTemplate,
  extractDefinitionFields,
  type BehaviorHostKind,
} from "../utils/behaviors";

interface BehaviorEditorProps {
  hostKind: BehaviorHostKind;
  node: RosNode;
  hostChannel?: RosChannel | null;
  channelsById: Map<string, RosChannel>;
  behavior: Behavior | null | undefined;
  onChange: (next: Behavior | null) => void;
}

const THRESHOLD_OPS: Array<{ value: ThresholdOp; label: string }> = [
  { value: "gt", label: ">" },
  { value: "gte", label: ">=" },
  { value: "lt", label: "<" },
  { value: "lte", label: "<=" },
  { value: "eq", label: "==" },
  { value: "neq", label: "!=" },
];

export function BehaviorEditor({
  hostKind,
  node,
  hostChannel,
  channelsById,
  behavior,
  onChange,
}: BehaviorEditorProps) {
  const interfaceDefinitions = useProjectStore((s) => s.interfaceDefinitions);
  const loadInterfaceDefinition = useProjectStore((s) => s.loadInterfaceDefinition);
  const [customFieldName, setCustomFieldName] = useState("");

  const options = useMemo(() => allowedBehaviorTemplates(hostKind), [hostKind]);

  const pubPorts: Array<{ port: Port; channel: RosChannel | undefined }> = useMemo(
    () =>
      node.ports
        .filter((p) => p.kind === "pub")
        .map((port) => ({ port, channel: channelsById.get(port.channelId) })),
    [node.ports, channelsById]
  );

  const targetPortId =
    behavior && "target_port_id" in behavior ? behavior.target_port_id : "";
  const targetChannel = useMemo(
    () => pubPorts.find((p) => p.port.id === targetPortId)?.channel ?? null,
    [pubPorts, targetPortId]
  );

  useEffect(() => {
    if (hostChannel?.type) {
      void loadInterfaceDefinition(hostChannel.type);
    }
  }, [hostChannel?.type, loadInterfaceDefinition]);

  useEffect(() => {
    if (targetChannel?.type) {
      void loadInterfaceDefinition(targetChannel.type);
    }
  }, [targetChannel?.type, loadInterfaceDefinition]);

  const inputFields = useMemo(
    () =>
      extractDefinitionFields(
        hostChannel?.type,
        hostChannel?.type ? interfaceDefinitions[hostChannel.type] : null,
        hostKind === "srv_server" ? "service_response" : "message"
      ),
    [hostChannel?.type, interfaceDefinitions, hostKind]
  );

  const targetFields = useMemo(
    () =>
      extractDefinitionFields(
        targetChannel?.type,
        targetChannel?.type ? interfaceDefinitions[targetChannel.type] : null,
        "message"
      ),
    [targetChannel?.type, interfaceDefinitions]
  );

  const handleTemplateSelect = (val: string) => {
    if (!val) {
      onChange(null);
      return;
    }
    const defaultPub = pubPorts[0]?.port.id ?? "";
    onChange(defaultBehaviorForTemplate(val as Behavior["template"], defaultPub));
  };

  if (node.ownership !== "generated") {
    return (
      <div className="rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2 py-1 text-[10px] text-[var(--bl-text-muted)]">
        Behavior templates are only available on generated nodes.
      </div>
    );
  }

  return (
    <div className="space-y-2 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-node-inset)] p-2">
      <div className="flex items-center justify-between gap-1.5">
        <span className="inline-flex items-center gap-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--bl-text-muted)]">
          <Cpu className="h-3 w-3 text-[#70b2ff]" />
          Behavior Modifier
        </span>
      </div>

      <select
        value={behavior?.template ?? ""}
        onChange={(e) => handleTemplateSelect(e.target.value)}
        className="inspector-input text-[11px]"
      >
        <option value="">None (TODO stub / custom code)</option>
        {options.map((opt) => (
          <option key={opt.template} value={opt.template}>
            {opt.label}
          </option>
        ))}
      </select>

      {behavior && (
        <div className="space-y-2 pt-0.5">
          {"target_port_id" in behavior && (
            <div>
              <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                Target Publisher (same node)
              </label>
              {pubPorts.length === 0 ? (
                <div className="rounded-[3px] border border-[#9e6514] bg-[#4a300b] px-2 py-1 text-[10px] text-[#ffd48a]">
                  Add a publisher port on this node first.
                </div>
              ) : (
                <select
                  value={behavior.target_port_id}
                  onChange={(e) =>
                    onChange({ ...behavior, target_port_id: e.target.value })
                  }
                  className="inspector-input font-mono text-[11px]"
                >
                  <option value="">Select publisher…</option>
                  {pubPorts.map(({ port, channel }) => (
                    <option key={port.id} value={port.id}>
                      {channel ? `${channel.name} (${channel.type})` : port.id}
                    </option>
                  ))}
                </select>
              )}
            </div>
          )}

          {behavior.template === "log_message" && (
            <>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Log Level
                </label>
                <select
                  value={behavior.level}
                  onChange={(e) =>
                    onChange({ ...behavior, level: e.target.value as LogLevel })
                  }
                  className="inspector-input text-[11px]"
                >
                  <option value="debug">debug</option>
                  <option value="info">info</option>
                  <option value="warn">warn</option>
                  <option value="error">error</option>
                </select>
              </div>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Fields to Log (empty = full message)
                </label>
                {inputFields.length > 0 && (
                  <div className="mb-1.5 flex flex-wrap gap-1">
                    {inputFields.map((lf) => {
                      const active = behavior.fields.includes(lf.path);
                      return (
                        <button
                          key={lf.path}
                          type="button"
                          onClick={() => {
                            const next = active
                              ? behavior.fields.filter((f) => f !== lf.path)
                              : [...behavior.fields, lf.path];
                            onChange({ ...behavior, fields: next });
                          }}
                          className={`rounded-[2px] border px-1.5 py-0.5 font-mono text-[10px] transition ${
                            active
                              ? "border-[var(--bl-accent)] bg-[var(--bl-accent)] text-white"
                              : "border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] text-[var(--bl-text-muted)] hover:text-[var(--bl-text-hi)]"
                          }`}
                          title={lf.fieldType}
                        >
                          {lf.path}
                        </button>
                      );
                    })}
                  </div>
                )}
                <input
                  type="text"
                  value={behavior.fields.join(", ")}
                  onChange={(e) =>
                    onChange({
                      ...behavior,
                      fields: e.target.value
                        .split(",")
                        .map((s) => s.trim())
                        .filter(Boolean),
                    })
                  }
                  placeholder="linear.x, angular.z (blank = whole msg)"
                  className="inspector-input font-mono text-[11px]"
                />
              </div>
            </>
          )}

          {behavior.template === "republish" && (
            <div>
              <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                Throttle (Hz, optional)
              </label>
              <input
                type="number"
                min={0.01}
                step={0.5}
                value={behavior.throttle_hz ?? ""}
                onChange={(e) => {
                  const raw = e.target.value.trim();
                  if (!raw) {
                    onChange({ ...behavior, throttle_hz: null });
                    return;
                  }
                  const n = Number(raw);
                  if (Number.isFinite(n)) {
                    onChange({ ...behavior, throttle_hz: n });
                  }
                }}
                placeholder="No throttle"
                className="inspector-input font-mono text-[11px]"
              />
            </div>
          )}

          {behavior.template === "publish_constant" && (
            <ConstantFieldsForm
              title="Message Fields"
              catalogFields={targetFields}
              values={behavior.fields}
              customFieldName={customFieldName}
              setCustomFieldName={setCustomFieldName}
              onChange={(fields) => onChange({ ...behavior, fields })}
            />
          )}

          {behavior.template === "waveform" && (
            <>
              <div className="grid grid-cols-2 gap-1.5">
                <div>
                  <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                    Mode
                  </label>
                  <select
                    value={behavior.mode}
                    onChange={(e) =>
                      onChange({ ...behavior, mode: e.target.value as WaveformMode })
                    }
                    className="inspector-input text-[11px]"
                  >
                    <option value="counter">Counter</option>
                    <option value="sine">Sine (A·sin 2πft)</option>
                    <option value="ramp">Ramp</option>
                  </select>
                </div>
                <div>
                  <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                    Target Field
                  </label>
                  {targetFields.length > 0 ? (
                    <select
                      value={behavior.field}
                      onChange={(e) =>
                        onChange({ ...behavior, field: e.target.value })
                      }
                      className="inspector-input font-mono text-[11px]"
                    >
                      {!targetFields.some((f) => f.path === behavior.field) && (
                        <option value={behavior.field}>{behavior.field}</option>
                      )}
                      {targetFields.map((lf) => (
                        <option key={lf.path} value={lf.path}>
                          {lf.path} ({lf.fieldType})
                        </option>
                      ))}
                    </select>
                  ) : (
                    <input
                      type="text"
                      value={behavior.field}
                      onChange={(e) =>
                        onChange({ ...behavior, field: e.target.value })
                      }
                      placeholder="data"
                      className="inspector-input font-mono text-[11px]"
                    />
                  )}
                </div>
              </div>

              <div className="grid grid-cols-3 gap-1.5">
                {behavior.mode !== "counter" && (
                  <div>
                    <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                      Amplitude
                    </label>
                    <input
                      type="number"
                      step={0.1}
                      value={behavior.amplitude ?? 1}
                      onChange={(e) =>
                        onChange({
                          ...behavior,
                          amplitude: Number(e.target.value) || 0,
                        })
                      }
                      className="inspector-input font-mono text-[11px]"
                    />
                  </div>
                )}
                {behavior.mode === "sine" && (
                  <div>
                    <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                      Freq (Hz)
                    </label>
                    <input
                      type="number"
                      step={0.1}
                      value={behavior.frequency_hz ?? 1}
                      onChange={(e) =>
                        onChange({
                          ...behavior,
                          frequency_hz: Number(e.target.value) || 0,
                        })
                      }
                      className="inspector-input font-mono text-[11px]"
                    />
                  </div>
                )}
                {behavior.mode !== "sine" && (
                  <div>
                    <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                      Step
                    </label>
                    <input
                      type="number"
                      step={0.1}
                      value={behavior.step ?? 1}
                      onChange={(e) =>
                        onChange({ ...behavior, step: Number(e.target.value) || 0 })
                      }
                      className="inspector-input font-mono text-[11px]"
                    />
                  </div>
                )}
              </div>
            </>
          )}

          {behavior.template === "field_math" && (
            <>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Output Field (on target pub)
                </label>
                {targetFields.length > 0 ? (
                  <select
                    value={behavior.output_field}
                    onChange={(e) =>
                      onChange({ ...behavior, output_field: e.target.value })
                    }
                    className="inspector-input font-mono text-[11px]"
                  >
                    {!targetFields.some(
                      (f) => f.path === behavior.output_field
                    ) && (
                      <option value={behavior.output_field}>
                        {behavior.output_field}
                      </option>
                    )}
                    {targetFields.map((lf) => (
                      <option key={lf.path} value={lf.path}>
                        {lf.path} ({lf.fieldType})
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    type="text"
                    value={behavior.output_field}
                    onChange={(e) =>
                      onChange({ ...behavior, output_field: e.target.value })
                    }
                    placeholder="data"
                    className="inspector-input font-mono text-[11px]"
                  />
                )}
              </div>

              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Expression (+ - * / abs min max clamp)
                </label>
                <input
                  type="text"
                  value={behavior.expression}
                  onChange={(e) =>
                    onChange({ ...behavior, expression: e.target.value })
                  }
                  placeholder="clamp(abs(linear.x) * 2.0, 0, 5)"
                  className="inspector-input font-mono text-[11px]"
                />
                {inputFields.length > 0 && (
                  <div className="mt-1 flex flex-wrap gap-1">
                    {inputFields.map((lf) => (
                      <button
                        key={lf.path}
                        type="button"
                        onClick={() =>
                          onChange({
                            ...behavior,
                            expression: behavior.expression
                              ? `${behavior.expression} ${lf.path}`
                              : lf.path,
                          })
                        }
                        title={`Insert input field ${lf.path} (${lf.fieldType})`}
                        className="rounded-[2px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-1 py-0.5 font-mono text-[9px] text-[var(--bl-text-muted)] hover:border-[var(--bl-accent)] hover:text-[var(--bl-text-hi)]"
                      >
                        +{lf.path}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </>
          )}

          {behavior.template === "threshold" && (
            <div className="grid grid-cols-3 gap-1.5">
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Input Field
                </label>
                {inputFields.length > 0 ? (
                  <select
                    value={behavior.input_field}
                    onChange={(e) =>
                      onChange({ ...behavior, input_field: e.target.value })
                    }
                    className="inspector-input font-mono text-[11px]"
                  >
                    {!inputFields.some((f) => f.path === behavior.input_field) && (
                      <option value={behavior.input_field}>
                        {behavior.input_field}
                      </option>
                    )}
                    {inputFields.map((lf) => (
                      <option key={lf.path} value={lf.path}>
                        {lf.path}
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    type="text"
                    value={behavior.input_field}
                    onChange={(e) =>
                      onChange({ ...behavior, input_field: e.target.value })
                    }
                    className="inspector-input font-mono text-[11px]"
                  />
                )}
              </div>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Op
                </label>
                <select
                  value={behavior.operator}
                  onChange={(e) =>
                    onChange({
                      ...behavior,
                      operator: e.target.value as ThresholdOp,
                    })
                  }
                  className="inspector-input font-mono text-[11px]"
                >
                  {THRESHOLD_OPS.map((op) => (
                    <option key={op.value} value={op.value}>
                      {op.label}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Value
                </label>
                <input
                  type="number"
                  step={0.1}
                  value={behavior.value ?? 0}
                  onChange={(e) =>
                    onChange({ ...behavior, value: Number(e.target.value) || 0 })
                  }
                  className="inspector-input font-mono text-[11px]"
                />
              </div>
            </div>
          )}

          {behavior.template === "echo_service" && (
            <>
              {(hostChannel?.type === "std_srvs/srv/Trigger" ||
                hostChannel?.type === "std_srvs/srv/SetBool") && (
                <div className="text-[10px] text-[var(--bl-text-muted)]">
                  Leave empty to return{" "}
                  <code className="font-mono">success=true, message=&quot;OK&quot;</code>.
                </div>
              )}
              <ConstantFieldsForm
                title="Response Fields"
                catalogFields={inputFields}
                values={behavior.fields}
                customFieldName={customFieldName}
                setCustomFieldName={setCustomFieldName}
                onChange={(fields) => onChange({ ...behavior, fields })}
              />
            </>
          )}

          {behavior.template === "fake_action" && (
            <div className="grid grid-cols-2 gap-1.5">
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Steps
                </label>
                <input
                  type="number"
                  min={1}
                  value={behavior.steps}
                  onChange={(e) =>
                    onChange({
                      ...behavior,
                      steps: Math.max(
                        1,
                        Number.parseInt(e.target.value || "1", 10)
                      ),
                    })
                  }
                  className="inspector-input font-mono text-[11px]"
                />
              </div>
              <div>
                <label className="mb-0.5 block text-[10px] text-[var(--bl-text-muted)]">
                  Step Delay (ms)
                </label>
                <input
                  type="number"
                  min={0}
                  step={50}
                  value={behavior.step_delay_ms}
                  onChange={(e) =>
                    onChange({
                      ...behavior,
                      step_delay_ms: Math.max(
                        0,
                        Number.parseInt(e.target.value || "0", 10)
                      ),
                    })
                  }
                  className="inspector-input font-mono text-[11px]"
                />
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function ConstantFieldsForm({
  title,
  catalogFields,
  values,
  customFieldName,
  setCustomFieldName,
  onChange,
}: {
  title: string;
  catalogFields: Array<{ path: string; fieldType: string }>;
  values: Record<string, string>;
  customFieldName: string;
  setCustomFieldName: (v: string) => void;
  onChange: (next: Record<string, string>) => void;
}) {
  const allKeys = useMemo(() => {
    const keys = new Set<string>(catalogFields.map((f) => f.path));
    for (const k of Object.keys(values)) {
      if (values[k] !== undefined) keys.add(k);
    }
    return Array.from(keys);
  }, [catalogFields, values]);

  const typeByPath = useMemo(
    () => new Map(catalogFields.map((f) => [f.path, f.fieldType])),
    [catalogFields]
  );

  const setField = (key: string, val: string) => {
    const next: Record<string, string> = {};
    for (const [k, v] of Object.entries(values)) {
      if (v !== undefined) next[k] = v;
    }
    if (val === "") {
      delete next[key];
    } else {
      next[key] = val;
    }
    onChange(next);
  };

  return (
    <div className="space-y-1.5">
      <div className="text-[10px] text-[var(--bl-text-muted)]">{title}</div>
      {allKeys.map((key) => {
        const fType = typeByPath.get(key);
        const val = values[key] ?? "";
        const isExtra = !fType;
        return (
          <div key={key} className="flex items-center gap-1">
            <span
              className="w-24 shrink-0 truncate font-mono text-[10px] text-[var(--bl-text-muted)]"
              title={fType ? `${key} (${fType})` : key}
            >
              {key}
            </span>
            <input
              type="text"
              value={val}
              onChange={(e) => setField(key, e.target.value)}
              placeholder={fType ?? "value"}
              className="inspector-input min-w-0 flex-1 font-mono text-[11px]"
            />
            {isExtra && (
              <button
                type="button"
                onClick={() => setField(key, "")}
                className="text-[#ff6b78] hover:text-[#ff9aa3]"
                title="Remove field"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            )}
          </div>
        );
      })}
      <div className="flex items-center gap-1 pt-0.5">
        <input
          type="text"
          value={customFieldName}
          onChange={(e) => setCustomFieldName(e.target.value)}
          placeholder="Add field (e.g. data)"
          className="inspector-input min-w-0 flex-1 font-mono text-[10px]"
        />
        <button
          type="button"
          onClick={() => {
            const k = customFieldName.trim();
            if (!k) return;
            setField(k, values[k] ?? "0");
            setCustomFieldName("");
          }}
          className="bl-btn !h-[21px] !px-2 !text-[10px]"
        >
          <Plus className="h-2.5 w-2.5" /> Add
        </button>
      </div>
    </div>
  );
}
