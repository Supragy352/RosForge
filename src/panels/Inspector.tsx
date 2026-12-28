import { useEffect, useMemo, useState } from "react";
import {
  Box,
  ChevronDown,
  ChevronRight,
  Clock,
  Code2,
  Cpu,
  ExternalLink,
  FolderOpen,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Search,
  Sliders,
  Trash2,
} from "lucide-react";
import {
  commands,
  type CustomQos,
  type LaunchFile,
  type Package,
  type PackageLang,
  type Param,
  type ParamType,
  type ParamValue,
  type Port,
  type QosDurability,
  type QosHistory,
  type QosPreset,
  type QosReliability,
  type RosChannel,
  type RosNode,
  type Timer,
} from "../bindings";
import {
  defaultParamValueForType,
  generateClientId,
  toPascalCase,
  useProjectStore,
} from "../store/useProjectStore";
import { useRunnerStore } from "../store/useRunnerStore";
import { behaviorLabel, isBehaviorHostPortKind } from "../utils/behaviors";
import { pickSourceFileDialog } from "../utils/dialog";
import { BehaviorEditor } from "./BehaviorEditor";

const LICENSES = [
  "Apache-2.0",
  "MIT",
  "BSD-3-Clause",
  "GPL-3.0-only",
  "LGPL-3.0-only",
  "Proprietary",
];

const PARAM_TYPES: ParamType[] = [
  "string",
  "int",
  "double",
  "bool",
  "string_array",
  "int_array",
  "double_array",
  "bool_array",
];

function formatParamValue(val: ParamValue): string {
  switch (val.kind) {
    case "bool":
      return val.value ? "true" : "false";
    case "int":
      return String(val.value);
    case "double":
      return String(val.value ?? 0);
    case "string":
      return val.value;
    case "bool_array":
      return val.value.map((b) => (b ? "true" : "false")).join(", ");
    case "int_array":
      return val.value.join(", ");
    case "double_array":
      return val.value.map((d) => String(d ?? 0)).join(", ");
    case "string_array":
      return val.value.join(", ");
  }
}

function parseParamValue(
  paramType: ParamType,
  raw: string
): { ok: true; value: ParamValue } | { ok: false; error: string } {
  const trimmed = raw.trim();
  switch (paramType) {
    case "string":
      return { ok: true, value: { kind: "string", value: raw } };
    case "bool":
      if (trimmed === "true" || trimmed === "false") {
        return { ok: true, value: { kind: "bool", value: trimmed === "true" } };
      }
      return { ok: false, error: "Expected true or false" };
    case "int": {
      if (!/^-?\d+$/.test(trimmed))
        return { ok: false, error: "Expected integer" };
      return {
        ok: true,
        value: { kind: "int", value: Number.parseInt(trimmed, 10) },
      };
    }
    case "double": {
      const n = Number(trimmed);
      if (trimmed === "" || Number.isNaN(n))
        return { ok: false, error: "Expected number" };
      return { ok: true, value: { kind: "double", value: n } };
    }
    case "bool_array": {
      if (!trimmed)
        return { ok: true, value: { kind: "bool_array", value: [] } };
      const parts = trimmed.split(",").map((s) => s.trim());
      if (parts.some((p) => p !== "true" && p !== "false")) {
        return { ok: false, error: "Comma-separated true/false" };
      }
      return {
        ok: true,
        value: { kind: "bool_array", value: parts.map((p) => p === "true") },
      };
    }
    case "int_array": {
      if (!trimmed)
        return { ok: true, value: { kind: "int_array", value: [] } };
      const parts = trimmed.split(",").map((s) => s.trim());
      if (parts.some((p) => !/^-?\d+$/.test(p))) {
        return { ok: false, error: "Comma-separated integers" };
      }
      return {
        ok: true,
        value: {
          kind: "int_array",
          value: parts.map((p) => Number.parseInt(p, 10)),
        },
      };
    }
    case "double_array": {
      if (!trimmed)
        return { ok: true, value: { kind: "double_array", value: [] } };
      const parts = trimmed.split(",").map((s) => s.trim());
      const nums = parts.map((p) => Number(p));
      if (nums.some((n) => Number.isNaN(n))) {
        return { ok: false, error: "Comma-separated numbers" };
      }
      return { ok: true, value: { kind: "double_array", value: nums } };
    }
    case "string_array": {
      if (!trimmed)
        return { ok: true, value: { kind: "string_array", value: [] } };
      return {
        ok: true,
        value: {
          kind: "string_array",
          value: trimmed.split(",").map((s) => s.trim()),
        },
      };
    }
  }
}

function SubPanel({
  title,
  defaultOpen = true,
  right,
  children,
}: {
  title: string;
  defaultOpen?: boolean;
  right?: React.ReactNode;
  children: React.ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="bl-subpanel overflow-hidden">
      <div className="flex h-[23px] items-center justify-between bg-[var(--bl-subpanel-header)] px-2">
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          className="flex min-w-0 flex-1 items-center gap-1 text-left text-[11px] font-medium text-[var(--bl-text)]"
        >
          {open ? (
            <ChevronDown className="h-3 w-3 shrink-0 text-[var(--bl-text-muted)]" />
          ) : (
            <ChevronRight className="h-3 w-3 shrink-0 text-[var(--bl-text-muted)]" />
          )}
          <span className="truncate">{title}</span>
        </button>
        {right && <div className="flex shrink-0 items-center gap-1">{right}</div>}
      </div>
      {open && <div className="space-y-2 p-2">{children}</div>}
    </div>
  );
}

function Field({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <label className="block space-y-0.5">
      <span className="block text-[10.5px] text-[var(--bl-text-muted)]">
        {label}
      </span>
      {children}
    </label>
  );
}

function PackageInspector({ pkg }: { pkg: Package }) {
  const project = useProjectStore((s) => s.project);
  const updatePackage = useProjectStore((s) => s.updatePackage);
  const deletePackage = useProjectStore((s) => s.deletePackage);
  const updateLaunchFile = useProjectStore((s) => s.updateLaunchFile);
  const addHandwrittenNode = useProjectStore((s) => s.addHandwrittenNode);
  const [tab, setTab] = useState<"props" | "launch">("props");
  const [hwOpen, setHwOpen] = useState(false);
  const [hwSourcePath, setHwSourcePath] = useState("");
  const [hwCandidates, setHwCandidates] = useState<string[]>([]);

  useEffect(() => {
    if (!hwOpen || !project) return;
    let active = true;
    void commands
      .listPackageSourceCandidates(project, pkg.id)
      .then((res) => {
        if (active) setHwCandidates(res.files);
      })
      .catch(() => {
        if (active) setHwCandidates([]);
      });
    return () => {
      active = false;
    };
  }, [hwOpen, project, pkg.id, pkg.nodes.length]);

  const hasGeneratedFiles = useMemo(() => {
    const hashes = project?.generatedFileHashes ?? {};
    return Object.keys(hashes).some((p) => p.startsWith(`src/${pkg.name}/`));
  }, [project?.generatedFileHashes, pkg.name]);

  const activeLaunch: LaunchFile = pkg.launchFiles[0] ?? {
    id: generateClientId(),
    name: `${pkg.name}.launch.py`,
    entries: pkg.nodes.map((n) => ({
      nodeId: n.id,
      nameOverride: null,
      namespace: null,
      remaps: [],
      paramOverrides: {},
    })),
  };

  const handleLangChange = (nextLang: PackageLang) => {
    if (nextLang === pkg.lang) return;
    if (hasGeneratedFiles) {
      const ok = window.confirm(
        `Package '${pkg.name}' has already been generated. Switch language to '${nextLang}' anyway? Existing generated files on disk may need cleanup.`
      );
      if (!ok) return;
    }
    updatePackage(pkg.id, { lang: nextLang });
  };

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between">
        <div className="inline-flex">
          <button
            type="button"
            onClick={() => setTab("props")}
            className={`h-[21px] rounded-l-[3px] border border-[var(--bl-btn-border)] px-2.5 text-[11px] font-medium ${
              tab === "props"
                ? "bg-[var(--bl-accent)] text-white"
                : "bg-[var(--bl-btn-bg)] text-[var(--bl-text-muted)]"
            }`}
          >
            Package
          </button>
          <button
            type="button"
            onClick={() => setTab("launch")}
            className={`h-[21px] rounded-r-[3px] border border-l-0 border-[var(--bl-btn-border)] px-2.5 text-[11px] font-medium ${
              tab === "launch"
                ? "bg-[var(--bl-accent)] text-white"
                : "bg-[var(--bl-btn-bg)] text-[var(--bl-text-muted)]"
            }`}
          >
            Launch
          </button>
        </div>

        <button
          type="button"
          onClick={() => {
            if (window.confirm(`Delete package '${pkg.name}' and its nodes?`)) {
              deletePackage(pkg.id);
            }
          }}
          title="Delete package"
          className="bl-btn !h-[21px] !px-1.5 text-[#ff6b78]"
        >
          <Trash2 className="h-3 w-3" />
        </button>
      </div>

      {tab === "props" ? (
        <>
          <SubPanel title="Package Metadata">
            <Field label="Name">
              <input
                type="text"
                value={pkg.name}
                onChange={(e) => updatePackage(pkg.id, { name: e.target.value })}
                className="inspector-input font-mono"
              />
            </Field>
            <div className="grid grid-cols-2 gap-1.5">
              <Field label="Build Type">
                <select
                  value={pkg.lang}
                  onChange={(e) =>
                    handleLangChange(e.target.value as PackageLang)
                  }
                  className="inspector-input"
                >
                  <option value="python">ament_python</option>
                  <option value="cpp">ament_cmake</option>
                </select>
              </Field>
              <Field label="Version">
                <input
                  type="text"
                  value={pkg.version}
                  onChange={(e) =>
                    updatePackage(pkg.id, { version: e.target.value })
                  }
                  className="inspector-input font-mono"
                />
              </Field>
            </div>
            <Field label="Description">
              <textarea
                rows={2}
                value={pkg.description}
                onChange={(e) =>
                  updatePackage(pkg.id, { description: e.target.value })
                }
                className="inspector-input"
              />
            </Field>
          </SubPanel>

          <SubPanel title="Manifest & Dependencies">
            <div className="grid grid-cols-2 gap-1.5">
              <Field label="Maintainer">
                <input
                  type="text"
                  value={pkg.maintainer.name}
                  onChange={(e) =>
                    updatePackage(pkg.id, {
                      maintainer: { ...pkg.maintainer, name: e.target.value },
                    })
                  }
                  className="inspector-input"
                />
              </Field>
              <Field label="Email">
                <input
                  type="email"
                  value={pkg.maintainer.email}
                  onChange={(e) =>
                    updatePackage(pkg.id, {
                      maintainer: { ...pkg.maintainer, email: e.target.value },
                    })
                  }
                  className="inspector-input"
                />
              </Field>
            </div>
            <Field label="License">
              <select
                value={pkg.license}
                onChange={(e) =>
                  updatePackage(pkg.id, { license: e.target.value })
                }
                className="inspector-input"
              >
                {LICENSES.map((lic) => (
                  <option key={lic} value={lic}>
                    {lic}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Extra Dependencies (comma-separated)">
              <input
                type="text"
                value={pkg.extraDeps.join(", ")}
                onChange={(e) =>
                  updatePackage(pkg.id, {
                    extraDeps: e.target.value
                      .split(",")
                      .map((s) => s.trim())
                      .filter(Boolean),
                  })
                }
                placeholder="tf2_ros, cv_bridge"
                className="inspector-input font-mono"
              />
            </Field>
          </SubPanel>

          <SubPanel
            title="Handwritten Sources"
            right={
              <button
                type="button"
                onClick={() => setHwOpen((v) => !v)}
                className="bl-btn !h-[18px] !px-1.5 !text-[10px]"
              >
                <Code2 className="h-2.5 w-2.5 text-[#70b2ff]" />
                {hwOpen ? "Close" : "Add…"}
              </button>
            }
          >
            {!hwOpen ? (
              <div className="text-[10.5px] text-[var(--bl-text-dim)]">
                Import an existing{" "}
                <code className="font-mono">
                  {pkg.lang === "python" ? ".py" : ".cpp"}
                </code>{" "}
                node file inside <code className="font-mono">src/{pkg.name}/</code>{" "}
                and register it in{" "}
                <code className="font-mono">
                  {pkg.lang === "python" ? "setup.py" : "CMakeLists.txt"}
                </code>
                .
              </div>
            ) : (
              <div className="space-y-2">
                <div className="flex items-center gap-1">
                  <input
                    type="text"
                    value={hwSourcePath}
                    onChange={(e) => setHwSourcePath(e.target.value)}
                    placeholder={
                      pkg.lang === "python"
                        ? `${pkg.name}/my_node.py`
                        : "src/my_node.cpp"
                    }
                    className="inspector-input flex-1 font-mono text-[11px]"
                  />
                  <button
                    type="button"
                    onClick={async () => {
                      const ws = project?.workspacePath ?? "";
                      const defaultDir = ws ? `${ws.replace(/\/+$/, "")}/src/${pkg.name}` : undefined;
                      const picked = await pickSourceFileDialog(
                        `Pick ${pkg.lang === "python" ? "Python" : "C++"} ROS 2 Node Source`,
                        pkg.lang === "python" ? ["py"] : ["cpp", "cc", "cxx"],
                        defaultDir
                      );
                      if (picked) setHwSourcePath(picked);
                    }}
                    title="Browse source file"
                    className="bl-btn !h-[22px] !px-1.5"
                  >
                    <FolderOpen className="h-3 w-3 text-[#ed9e5c]" />
                  </button>
                </div>

                {hwCandidates.length > 0 && (
                  <div className="space-y-0.5">
                    <span className="block text-[10px] text-[var(--bl-text-muted)]">
                      Unregistered files in src/{pkg.name}/:
                    </span>
                    <div className="max-h-28 space-y-[1px] overflow-y-auto rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-0.5">
                      {hwCandidates.map((cand) => (
                        <button
                          key={cand}
                          type="button"
                          onClick={() => setHwSourcePath(cand)}
                          className={`block w-full truncate rounded-[2px] px-2 py-[2px] text-left font-mono text-[10.5px] ${
                            hwSourcePath === cand
                              ? "bg-[var(--bl-accent)] text-white"
                              : "text-[var(--bl-text)] hover:bg-white/[0.06]"
                          }`}
                        >
                          {cand}
                        </button>
                      ))}
                    </div>
                  </div>
                )}

                <button
                  type="button"
                  disabled={!hwSourcePath.trim()}
                  onClick={async () => {
                    const ok = await addHandwrittenNode(pkg.id, hwSourcePath);
                    if (ok) {
                      setHwSourcePath("");
                      setHwOpen(false);
                    }
                  }}
                  className="bl-btn-primary w-full justify-center"
                >
                  <Plus className="h-3 w-3" />
                  Add Handwritten Node
                </button>
              </div>
            )}
          </SubPanel>
        </>
      ) : (
        <SubPanel title={`Launch (${pkg.nodes.length} nodes)`}>
          <Field label="Launch File Name">
            <input
              type="text"
              value={activeLaunch.name}
              onChange={(e) =>
                updateLaunchFile(pkg.id, {
                  ...activeLaunch,
                  name: e.target.value,
                })
              }
              className="inspector-input font-mono"
            />
          </Field>

          <div className="space-y-1.5 pt-1">
            {pkg.nodes.map((node) => {
              const entry = activeLaunch.entries.find(
                (e) => e.nodeId === node.id
              ) ?? {
                nodeId: node.id,
                nameOverride: null,
                namespace: null,
                remaps: [],
                paramOverrides: {},
              };

              const saveEntry = (nextEntry: typeof entry) => {
                const exists = activeLaunch.entries.some(
                  (e) => e.nodeId === node.id
                );
                const entries = exists
                  ? activeLaunch.entries.map((e) =>
                      e.nodeId === node.id ? nextEntry : e
                    )
                  : [...activeLaunch.entries, nextEntry];
                updateLaunchFile(pkg.id, { ...activeLaunch, entries });
              };

              const remaps = entry.remaps ?? [];

              return (
                <div
                  key={node.id}
                  className="space-y-1.5 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-node-inset)] p-2"
                >
                  <div className="font-mono text-[11px] font-semibold text-[#70b2ff]">
                    {node.name}
                  </div>
                  <div className="grid grid-cols-2 gap-1.5">
                    <Field label="Name Override">
                      <input
                        type="text"
                        value={entry.nameOverride ?? ""}
                        onChange={(e) =>
                          saveEntry({
                            ...entry,
                            nameOverride: e.target.value.trim() || null,
                          })
                        }
                        placeholder={node.name}
                        className="inspector-input font-mono"
                      />
                    </Field>
                    <Field label="Namespace">
                      <input
                        type="text"
                        value={entry.namespace ?? ""}
                        onChange={(e) =>
                          saveEntry({
                            ...entry,
                            namespace: e.target.value.trim() || null,
                          })
                        }
                        placeholder="/"
                        className="inspector-input font-mono"
                      />
                    </Field>
                  </div>

                  <div>
                    <div className="mb-1 flex items-center justify-between">
                      <span className="text-[10px] text-[var(--bl-text-muted)]">
                        Remappings
                      </span>
                      <button
                        type="button"
                        onClick={() =>
                          saveEntry({
                            ...entry,
                            remaps: [...remaps, ["/from", "/to"]],
                          })
                        }
                        className="inline-flex items-center gap-0.5 text-[10px] text-[#70b2ff] hover:underline"
                      >
                        <Plus className="h-2.5 w-2.5" /> Add
                      </button>
                    </div>
                    {remaps.map(([from, to], rIdx) => (
                      <div key={rIdx} className="mb-1 flex items-center gap-1">
                        <input
                          type="text"
                          value={from}
                          onChange={(e) => {
                            const next = remaps.map((r, i) =>
                              i === rIdx
                                ? ([e.target.value, r[1]] as [string, string])
                                : r
                            );
                            saveEntry({ ...entry, remaps: next });
                          }}
                          className="inspector-input w-1/2 font-mono text-[11px]"
                        />
                        <span className="text-[var(--bl-text-dim)]">→</span>
                        <input
                          type="text"
                          value={to}
                          onChange={(e) => {
                            const next = remaps.map((r, i) =>
                              i === rIdx
                                ? ([r[0], e.target.value] as [string, string])
                                : r
                            );
                            saveEntry({ ...entry, remaps: next });
                          }}
                          className="inspector-input w-1/2 font-mono text-[11px]"
                        />
                        <button
                          type="button"
                          onClick={() =>
                            saveEntry({
                              ...entry,
                              remaps: remaps.filter((_, i) => i !== rIdx),
                            })
                          }
                          className="text-[#ff6b78]"
                        >
                          <Trash2 className="h-3 w-3" />
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
        </SubPanel>
      )}
    </div>
  );
}

function PortRowEditor({
  pkgId,
  node,
  port,
  channel,
  channelsById,
}: {
  pkgId: string;
  node: RosNode;
  port: Port;
  channel: RosChannel | undefined;
  channelsById: Map<string, RosChannel>;
}) {
  const updatePort = useProjectStore((s) => s.updatePort);
  const deletePort = useProjectStore((s) => s.deletePort);
  const openCodeLocation = useRunnerStore((s) => s.openCodeLocation);
  const [expanded, setExpanded] = useState(false);

  const nodeId = node.id;
  const channelName = channel?.name ?? "(missing)";
  const behBadge = behaviorLabel(port.behavior);
  const isCodeOwned = port.origin === "code" || node.ownership === "handwritten";

  const presetValue = port.qos.preset;
  const customQos: CustomQos =
    port.qos.preset === "custom"
      ? port.qos
      : {
          depth: 10,
          reliability: "reliable",
          durability: "volatile",
          history: "keep_last",
        };

  const setPreset = (next: string) => {
    let qos: QosPreset;
    if (next === "custom") {
      qos = { preset: "custom", ...customQos };
    } else {
      qos = {
        preset: next as
          | "default"
          | "sensor_data"
          | "services_default"
          | "system_default",
      };
    }
    updatePort(pkgId, nodeId, port.id, { qos });
  };

  return (
    <div className="rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-1.5 text-[11px]">
      <div className="flex items-center justify-between gap-1">
        <button
          type="button"
          onClick={() => setExpanded(!expanded)}
          className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
        >
          {expanded ? (
            <ChevronDown className="h-3 w-3 shrink-0 text-[var(--bl-text-dim)]" />
          ) : (
            <ChevronRight className="h-3 w-3 shrink-0 text-[var(--bl-text-dim)]" />
          )}
          <span className="rounded-[2px] bg-[var(--bl-btn-bg)] px-1 py-[1px] font-mono text-[9px] uppercase text-[var(--bl-text-muted)]">
            {port.kind}
          </span>
          <span className="truncate font-mono text-[11px]">{channelName}</span>
          {port.origin === "code" && (
            <span
              title="Parsed from source code (origin: code)"
              className="shrink-0 rounded-[2px] bg-black/30 px-1 py-[1px] font-mono text-[9px] text-[#70b2ff]"
            >
              &lt;/&gt;
            </span>
          )}
          {behBadge && (
            <span className="shrink-0 rounded-[2px] bg-[var(--bl-accent)]/30 px-1 py-[1px] font-mono text-[9px] text-[#9ec3ff]">
              {behBadge}
            </span>
          )}
        </button>
        <div className="flex shrink-0 items-center gap-1">
          {port.codeLocation && (
            <button
              type="button"
              onClick={() => void openCodeLocation(port.codeLocation!)}
              title={`Open in editor (${port.codeLocation.file}:${port.codeLocation.line})`}
              className="bl-btn !h-[18px] !px-1 font-mono !text-[9.5px] text-[#70b2ff]"
            >
              <ExternalLink className="h-2.5 w-2.5" />
              L{port.codeLocation.line}
            </button>
          )}
          {!isCodeOwned && (
            <button
              type="button"
              onClick={() => deletePort(pkgId, nodeId, port.id)}
              className="rounded-[2px] p-0.5 text-[#ff6b78] hover:bg-white/[0.06]"
              title="Delete port"
            >
              <Trash2 className="h-3 w-3" />
            </button>
          )}
        </div>
      </div>

      {expanded && (
        <div className="mt-2 space-y-2 border-t border-[var(--bl-input-border)] pt-2">
          {isCodeOwned && (
            <div className="flex items-center justify-between gap-2 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-node-inset)] px-2 py-1 text-[10px] text-[var(--bl-text-muted)]">
              <span>Read-only: defined in source code.</span>
              {port.codeLocation && (
                <button
                  type="button"
                  onClick={() => void openCodeLocation(port.codeLocation!)}
                  className="inline-flex shrink-0 items-center gap-1 text-[#70b2ff] hover:underline"
                >
                  <ExternalLink className="h-2.5 w-2.5" />
                  Open in editor
                </button>
              )}
            </div>
          )}
          <Field label="QoS Profile">
            <select
              disabled={isCodeOwned}
              title={
                isCodeOwned
                  ? "QoS is parsed from source code; edit in your external editor."
                  : undefined
              }
              value={presetValue}
              onChange={(e) => setPreset(e.target.value)}
              className="inspector-input text-[11px] disabled:opacity-60"
            >
              <option value="default">default (Reliable, depth 10)</option>
              <option value="sensor_data">sensor_data (Best Effort)</option>
              <option value="services_default">services_default</option>
              <option value="system_default">system_default</option>
              <option value="custom">custom…</option>
            </select>
          </Field>

          {port.qos.preset === "custom" && (
            <div className="grid grid-cols-2 gap-1.5">
              <Field label="Depth">
                <input
                  type="number"
                  min={1}
                  value={customQos.depth}
                  onChange={(e) =>
                    updatePort(pkgId, nodeId, port.id, {
                      qos: {
                        preset: "custom",
                        ...customQos,
                        depth: Math.max(
                          1,
                          Number.parseInt(e.target.value || "1", 10)
                        ),
                      },
                    })
                  }
                  className="inspector-input font-mono text-[11px]"
                />
              </Field>
              <Field label="Reliability">
                <select
                  value={customQos.reliability}
                  onChange={(e) =>
                    updatePort(pkgId, nodeId, port.id, {
                      qos: {
                        preset: "custom",
                        ...customQos,
                        reliability: e.target.value as QosReliability,
                      },
                    })
                  }
                  className="inspector-input text-[11px]"
                >
                  <option value="reliable">reliable</option>
                  <option value="best_effort">best_effort</option>
                  <option value="system_default">system_default</option>
                </select>
              </Field>
              <Field label="Durability">
                <select
                  value={customQos.durability}
                  onChange={(e) =>
                    updatePort(pkgId, nodeId, port.id, {
                      qos: {
                        preset: "custom",
                        ...customQos,
                        durability: e.target.value as QosDurability,
                      },
                    })
                  }
                  className="inspector-input text-[11px]"
                >
                  <option value="volatile">volatile</option>
                  <option value="transient_local">transient_local</option>
                  <option value="system_default">system_default</option>
                </select>
              </Field>
              <Field label="History">
                <select
                  value={customQos.history}
                  onChange={(e) =>
                    updatePort(pkgId, nodeId, port.id, {
                      qos: {
                        preset: "custom",
                        ...customQos,
                        history: e.target.value as QosHistory,
                      },
                    })
                  }
                  className="inspector-input text-[11px]"
                >
                  <option value="keep_last">keep_last</option>
                  <option value="keep_all">keep_all</option>
                  <option value="system_default">system_default</option>
                </select>
              </Field>
            </div>
          )}

          {!isCodeOwned && isBehaviorHostPortKind(port.kind) && (
            <BehaviorEditor
              hostKind={port.kind}
              node={node}
              hostChannel={channel}
              channelsById={channelsById}
              behavior={port.behavior}
              onChange={(behavior) =>
                updatePort(pkgId, nodeId, port.id, { behavior })
              }
            />
          )}
        </div>
      )}
    </div>
  );
}

function TimerRowEditor({
  pkgId,
  node,
  timer,
  timerUnit,
  channelsById,
}: {
  pkgId: string;
  node: RosNode;
  timer: Timer;
  timerUnit: "ms" | "hz";
  channelsById: Map<string, RosChannel>;
}) {
  const updateTimer = useProjectStore((s) => s.updateTimer);
  const deleteTimer = useProjectStore((s) => s.deleteTimer);
  const [expanded, setExpanded] = useState(false);

  const behBadge = behaviorLabel(timer.behavior);
  const isCodeOwned = timer.origin === "code" || node.ownership === "handwritten";
  const displayVal =
    timerUnit === "ms"
      ? timer.periodMs
      : Number((1000 / Math.max(1, timer.periodMs)).toFixed(2));

  return (
    <div className="space-y-1.5 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-1.5">
      <div className="flex items-center gap-1">
        {timer.origin === "code" && (
          <span
            title="Parsed from source code (origin: code)"
            className="rounded-[2px] bg-black/30 px-1 py-[1px] font-mono text-[9px] text-[#70b2ff]"
          >
            &lt;/&gt;
          </span>
        )}
        <input
          type="text"
          disabled={isCodeOwned}
          title={isCodeOwned ? "Timer defined in source code (read-only)" : undefined}
          value={timer.name}
          onChange={(e) =>
            updateTimer(pkgId, node.id, timer.id, { name: e.target.value })
          }
          className="inspector-input min-w-0 flex-1 font-mono text-[11px] disabled:opacity-60"
        />
        <input
          type="number"
          disabled={isCodeOwned}
          title={isCodeOwned ? "Timer period defined in source code (read-only)" : undefined}
          min={timerUnit === "ms" ? 1 : 0.01}
          step={timerUnit === "ms" ? 10 : 0.5}
          value={displayVal}
          onChange={(e) => {
            const n = Number(e.target.value);
            if (!Number.isFinite(n) || n <= 0) return;
            const periodMs =
              timerUnit === "ms"
                ? Math.max(1, Math.round(n))
                : Math.max(1, Math.round(1000 / n));
            updateTimer(pkgId, node.id, timer.id, { periodMs });
          }}
          className="inspector-input w-16 font-mono text-[11px] disabled:opacity-60"
        />
        <span className="font-mono text-[10px] text-[var(--bl-text-dim)]">
          {timerUnit}
        </span>
        {!isCodeOwned && (
          <>
            <button
              type="button"
              onClick={() => setExpanded((v) => !v)}
              className={`bl-btn !h-[21px] !px-1.5 font-mono !text-[9.5px] ${
                behBadge ? "!border-[var(--bl-accent)] !bg-[var(--bl-accent)] !text-white" : ""
              }`}
              title="Configure timer behavior template"
            >
              {behBadge ?? "Mod"}
            </button>
            <button
              type="button"
              onClick={() => deleteTimer(pkgId, node.id, timer.id)}
              className="rounded-[2px] p-1 text-[#ff6b78] hover:bg-white/[0.06]"
            >
              <Trash2 className="h-3 w-3" />
            </button>
          </>
        )}
      </div>

      {!isCodeOwned && expanded && (
        <BehaviorEditor
          hostKind="timer"
          node={node}
          channelsById={channelsById}
          behavior={timer.behavior}
          onChange={(behavior) =>
            updateTimer(pkgId, node.id, timer.id, { behavior })
          }
        />
      )}
    </div>
  );
}

function ParamRowEditor({
  pkgId,
  nodeId,
  isHandwrittenNode,
  param,
}: {
  pkgId: string;
  nodeId: string;
  isHandwrittenNode: boolean;
  param: Param;
}) {
  const updateParam = useProjectStore((s) => s.updateParam);
  const deleteParam = useProjectStore((s) => s.deleteParam);
  const [draft, setDraft] = useState(() => formatParamValue(param.default));
  const [parseErr, setParseErr] = useState<string | null>(null);
  const isCodeOwned = param.origin === "code" || isHandwrittenNode;

  return (
    <div className="space-y-1.5 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-1.5">
      <div className="flex items-center gap-1">
        {param.origin === "code" && (
          <span
            title="Parsed from source code (origin: code)"
            className="rounded-[2px] bg-black/30 px-1 py-[1px] font-mono text-[9px] text-[#70b2ff]"
          >
            &lt;/&gt;
          </span>
        )}
        <input
          type="text"
          disabled={isCodeOwned}
          title={isCodeOwned ? "Parameter declared in source code (read-only)" : undefined}
          value={param.name}
          onChange={(e) =>
            updateParam(pkgId, nodeId, param.id, { name: e.target.value })
          }
          placeholder="param_name"
          className="inspector-input flex-1 font-mono text-[11px] disabled:opacity-60"
        />
        <select
          disabled={isCodeOwned}
          value={param.type}
          onChange={(e) => {
            const nextType = e.target.value as ParamType;
            const nextVal = defaultParamValueForType(nextType);
            setDraft(formatParamValue(nextVal));
            setParseErr(null);
            updateParam(pkgId, nodeId, param.id, {
              type: nextType,
              default: nextVal,
            });
          }}
          className="inspector-input w-24 text-[11px] disabled:opacity-60"
        >
          {PARAM_TYPES.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </select>
        {!isCodeOwned && (
          <button
            type="button"
            onClick={() => deleteParam(pkgId, nodeId, param.id)}
            className="rounded-[2px] p-1 text-[#ff6b78] hover:bg-white/[0.06]"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        )}
      </div>

      {param.type === "bool" ? (
        <label className="flex items-center gap-2 text-[11px] text-[var(--bl-text-muted)]">
          <input
            type="checkbox"
            disabled={isCodeOwned}
            checked={param.default.kind === "bool" && param.default.value}
            onChange={(e) => {
              setDraft(e.target.checked ? "true" : "false");
              updateParam(pkgId, nodeId, param.id, {
                default: { kind: "bool", value: e.target.checked },
              });
            }}
          />
          Default: {param.default.kind === "bool" && param.default.value ? "true" : "false"}
        </label>
      ) : (
        <div>
          <input
            type="text"
            disabled={isCodeOwned}
            value={draft}
            onChange={(e) => {
              const raw = e.target.value;
              setDraft(raw);
              const parsed = parseParamValue(param.type, raw);
              if (parsed.ok) {
                setParseErr(null);
                updateParam(pkgId, nodeId, param.id, { default: parsed.value });
              } else {
                setParseErr(parsed.error);
              }
            }}
            placeholder="Default value"
            className={`inspector-input font-mono text-[11px] disabled:opacity-60 ${
              parseErr ? "!border-[#ff596c]" : ""
            }`}
          />
          {parseErr && (
            <div className="mt-0.5 text-[10px] text-[#ff6b78]">{parseErr}</div>
          )}
        </div>
      )}

      {!isCodeOwned && (
        <input
          type="text"
          value={param.description}
          onChange={(e) =>
            updateParam(pkgId, nodeId, param.id, { description: e.target.value })
          }
          placeholder="Description (optional)"
          className="inspector-input text-[11px]"
        />
      )}
    </div>
  );
}

function NodeInspector({ pkgId, node }: { pkgId: string; node: RosNode }) {
  const project = useProjectStore((s) => s.project);
  const updateNode = useProjectStore((s) => s.updateNode);
  const deleteNode = useProjectStore((s) => s.deleteNode);
  const addParam = useProjectStore((s) => s.addParam);
  const addTimer = useProjectStore((s) => s.addTimer);
  const convertNodeToHandwritten = useProjectStore(
    (s) => s.convertNodeToHandwritten
  );
  const syncWorkspaceNow = useProjectStore((s) => s.syncWorkspaceNow);
  const syncing = useProjectStore((s) => s.syncing);
  const building = useRunnerStore((s) => s.building);
  const runSingleNode = useRunnerStore((s) => s.runSingleNode);
  const openNodeSource = useRunnerStore((s) => s.openNodeSource);
  const [timerUnit, setTimerUnit] = useState<"ms" | "hz">("ms");
  const [convertPromptOpen, setConvertPromptOpen] = useState(false);
  const [stripMarkers, setStripMarkers] = useState(true);

  const isHandwritten = node.ownership === "handwritten";

  const pkg = project?.packages.find((p) => p.id === pkgId) ?? null;
  const channelsById = useMemo(
    () => new Map((project?.channels ?? []).map((c) => [c.id, c])),
    [project?.channels]
  );

  const handleNameChange = (nextName: string) => {
    const patch: Partial<RosNode> = { name: nextName };
    if (node.executable === node.name) {
      patch.executable = nextName;
    }
    if (node.className === toPascalCase(node.name)) {
      patch.className = toPascalCase(nextName);
    }
    updateNode(pkgId, node.id, patch);
  };

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-1">
        <span className="font-mono text-[11px] font-semibold text-[var(--bl-text-hi)]">
          {node.name}
        </span>
        <div className="flex items-center gap-1">
          {pkg && (
            <>
              <button
                type="button"
                disabled={building}
                onClick={() => void runSingleNode(pkg, node)}
                title={`Run node (ros2 run ${pkg.name} ${node.executable || node.name})`}
                className="bl-btn !h-[20px] !px-2 !text-[10px]"
              >
                <Play className="h-2.5 w-2.5 text-[#78f244]" />
                Run
              </button>
              <button
                type="button"
                onClick={() => void openNodeSource(pkg, node)}
                title="Open generated source file in external editor"
                className="bl-btn !h-[20px] !px-2 !text-[10px]"
              >
                <ExternalLink className="h-2.5 w-2.5 text-[#70b2ff]" />
                Source
              </button>
            </>
          )}
          <button
            type="button"
            onClick={() => deleteNode(pkgId, node.id)}
            className="bl-btn !h-[20px] !px-1.5 text-[#ff6b78]"
            title="Delete node"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        </div>
      </div>

      <SubPanel title="Node Identity">
        <Field label="Node Name">
          <input
            type="text"
            disabled={isHandwritten}
            title={
              isHandwritten
                ? "Handwritten node name is parsed from source code"
                : undefined
            }
            value={node.name}
            onChange={(e) => handleNameChange(e.target.value)}
            className="inspector-input font-mono disabled:opacity-60"
          />
        </Field>
        <div className="grid grid-cols-2 gap-1.5">
          <Field label="Executable">
            <input
              type="text"
              value={node.executable}
              onChange={(e) =>
                updateNode(pkgId, node.id, { executable: e.target.value })
              }
              className="inspector-input font-mono"
            />
          </Field>
          <Field label="Class Name">
            <input
              type="text"
              disabled={isHandwritten}
              title={
                isHandwritten
                  ? "Handwritten class name is parsed from source code"
                  : undefined
              }
              value={node.className}
              onChange={(e) =>
                updateNode(pkgId, node.id, { className: e.target.value })
              }
              className="inspector-input font-mono disabled:opacity-60"
            />
          </Field>
        </div>
        <div className="grid grid-cols-2 gap-1.5">
          <Field label="Namespace">
            <input
              type="text"
              disabled={isHandwritten}
              value={node.namespace}
              onChange={(e) =>
                updateNode(pkgId, node.id, { namespace: e.target.value })
              }
              placeholder="/"
              className="inspector-input font-mono disabled:opacity-60"
            />
          </Field>
          <Field label="Ownership">
            <div className="flex items-center justify-between rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2 py-[3px] font-mono text-[11px] capitalize text-[var(--bl-text-muted)]">
              <span>{node.ownership}</span>
              {!isHandwritten && (
                <button
                  type="button"
                  onClick={() => setConvertPromptOpen((v) => !v)}
                  className="text-[10px] text-[#70b2ff] hover:underline"
                >
                  Convert…
                </button>
              )}
            </div>
          </Field>
        </div>

        {!isHandwritten && convertPromptOpen && (
          <div className="space-y-2 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-node-inset)] p-2 text-[10.5px]">
            <div className="font-medium text-[var(--bl-text-hi)]">
              Convert &lsquo;{node.name}&rsquo; to Handwritten?
            </div>
            <div className="text-[var(--bl-text-muted)]">
              RosForge will stop overwriting this node&rsquo;s source file while
              keeping <code className="font-mono">package.xml</code> and build
              targets managed. One-way in v1.
            </div>
            <label className="flex items-center gap-1.5 text-[var(--bl-text)]">
              <input
                type="checkbox"
                checked={stripMarkers}
                onChange={(e) => setStripMarkers(e.target.checked)}
              />
              <span>Remove rosforge:user region markers</span>
            </label>
            <div className="flex items-center justify-end gap-1.5">
              <button
                type="button"
                onClick={() => setConvertPromptOpen(false)}
                className="bl-btn !h-[20px] !px-2 !text-[10px]"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={async () => {
                  const ok = await convertNodeToHandwritten(
                    pkgId,
                    node.id,
                    stripMarkers
                  );
                  if (ok) setConvertPromptOpen(false);
                }}
                className="bl-btn-primary !h-[20px] !px-2 !text-[10px]"
              >
                Convert to Handwritten
              </button>
            </div>
          </div>
        )}

        {isHandwritten && (
          <div className="flex items-center justify-between gap-2 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-node-inset)] px-2 py-1.5 text-[10.5px] text-[var(--bl-text-muted)]">
            <span className="truncate font-mono" title={node.sourceFile ?? undefined}>
              &lt;/&gt; {node.sourceFile ?? "handwritten source"}
            </span>
            <button
              type="button"
              disabled={syncing}
              onClick={() => void syncWorkspaceNow()}
              title="Re-parse handwritten source from disk"
              className="bl-btn !h-[18px] shrink-0 !px-1.5 !text-[9.5px]"
            >
              <RefreshCw className={`h-2.5 w-2.5 ${syncing ? "animate-spin" : ""}`} />
              Sync
            </button>
          </div>
        )}
      </SubPanel>

      <SubPanel title={`Sockets & Behaviors (${node.ports.length})`}>
        {node.ports.length === 0 ? (
          <div className="text-[10.5px] text-[var(--bl-text-dim)]">
            Drag from a node socket to wire topics, services, or actions.
          </div>
        ) : (
          <div className="space-y-1">
            {node.ports.map((pt) => (
              <PortRowEditor
                key={pt.id}
                pkgId={pkgId}
                node={node}
                port={pt}
                channel={channelsById.get(pt.channelId)}
                channelsById={channelsById}
              />
            ))}
          </div>
        )}
      </SubPanel>

      <SubPanel
        title={`Parameters (${node.params.length})`}
        right={
          !isHandwritten ? (
            <button
              type="button"
              onClick={() => addParam(pkgId, node.id)}
              className="bl-btn !h-[18px] !px-1.5 !text-[10px]"
            >
              <Plus className="h-2.5 w-2.5" /> Add
            </button>
          ) : undefined
        }
      >
        {node.params.length === 0 ? (
          <div className="text-[10.5px] text-[var(--bl-text-dim)]">
            No parameters declared.
          </div>
        ) : (
          <div className="space-y-1">
            {node.params.map((pr) => (
              <ParamRowEditor
                key={pr.id}
                pkgId={pkgId}
                nodeId={node.id}
                isHandwrittenNode={isHandwritten}
                param={pr}
              />
            ))}
          </div>
        )}
      </SubPanel>

      <SubPanel
        title={`Timers (${node.timers.length})`}
        right={
          <>
            <button
              type="button"
              onClick={() => setTimerUnit(timerUnit === "ms" ? "hz" : "ms")}
              className="bl-btn !h-[18px] !px-1.5 font-mono !text-[9.5px]"
              title="Toggle ms / Hz"
            >
              {timerUnit}
            </button>
            {!isHandwritten && (
              <button
                type="button"
                onClick={() => addTimer(pkgId, node.id)}
                className="bl-btn !h-[18px] !px-1.5 !text-[10px]"
              >
                <Plus className="h-2.5 w-2.5" /> Add
              </button>
            )}
          </>
        }
      >
        {node.timers.length === 0 ? (
          <div className="text-[10.5px] text-[var(--bl-text-dim)]">
            No wall timers configured.
          </div>
        ) : (
          <div className="space-y-1">
            {node.timers.map((timer) => (
              <TimerRowEditor
                key={timer.id}
                pkgId={pkgId}
                node={node}
                timer={timer}
                timerUnit={timerUnit}
                channelsById={channelsById}
              />
            ))}
          </div>
        )}
      </SubPanel>
    </div>
  );
}

function ChannelInspector({ channel }: { channel: RosChannel }) {
  const catalog = useProjectStore((s) => s.catalog);
  const loadingCatalog = useProjectStore((s) => s.loadingCatalog);
  const loadCatalog = useProjectStore((s) => s.loadCatalog);
  const updateChannel = useProjectStore((s) => s.updateChannel);
  const deleteChannel = useProjectStore((s) => s.deleteChannel);
  const [typeSearch, setTypeSearch] = useState("");

  const candidates = useMemo(() => {
    if (!catalog) return [];
    const list =
      channel.kind === "topic"
        ? catalog.messages
        : channel.kind === "service"
          ? catalog.services
          : catalog.actions;
    const q = typeSearch.trim().toLowerCase();
    if (!q) return list.slice(0, 60);
    const terms = q.split(/\s+/);
    return list
      .filter((t) => {
        const low = t.toLowerCase();
        return terms.every((term) => low.includes(term));
      })
      .slice(0, 60);
  }, [catalog, channel.kind, typeSearch]);

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between">
        <span className="font-mono text-[11px] font-semibold uppercase text-[var(--bl-text-hi)]">
          {channel.kind}
        </span>
        <button
          type="button"
          onClick={() => deleteChannel(channel.id)}
          className="bl-btn !h-[20px] !px-1.5 text-[#ff6b78]"
          title="Delete channel"
        >
          <Trash2 className="h-3 w-3" />
        </button>
      </div>

      <SubPanel title="Channel Properties">
        <Field label="Channel Name">
          <input
            type="text"
            value={channel.name}
            onChange={(e) => updateChannel(channel.id, { name: e.target.value })}
            placeholder="/chatter"
            className="inspector-input font-mono"
          />
        </Field>
        <Field label="Interface Type">
          <input
            type="text"
            value={channel.type}
            onChange={(e) => updateChannel(channel.id, { type: e.target.value })}
            placeholder="std_msgs/msg/String"
            className="inspector-input font-mono"
          />
        </Field>
      </SubPanel>

      <SubPanel
        title={`Interface Catalog${catalog ? ` (${catalog.source})` : ""}`}
        right={
          <button
            type="button"
            disabled={loadingCatalog}
            onClick={() => void loadCatalog(true)}
            className="bl-btn !h-[18px] !px-1.5 !text-[10px]"
          >
            <RefreshCw
              className={`h-2.5 w-2.5 ${loadingCatalog ? "animate-spin" : ""}`}
            />
            Sync
          </button>
        }
      >
        <div className="flex items-center gap-1.5 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2 py-1">
          <Search className="h-3 w-3 text-[var(--bl-text-dim)]" />
          <input
            type="text"
            value={typeSearch}
            onChange={(e) => setTypeSearch(e.target.value)}
            placeholder={`Filter ${channel.kind} interfaces…`}
            className="flex-1 bg-transparent text-[11px] outline-none"
          />
        </div>

        <div className="max-h-56 space-y-[1px] overflow-y-auto rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-0.5">
          {candidates.length === 0 ? (
            <div className="py-2 text-center text-[10.5px] text-[var(--bl-text-dim)]">
              {catalog ? "No matching types" : "Loading catalog…"}
            </div>
          ) : (
            candidates.map((iface) => (
              <button
                key={iface}
                type="button"
                onClick={() => updateChannel(channel.id, { type: iface })}
                className={`block w-full truncate rounded-[2px] px-2 py-[3px] text-left font-mono text-[10.5px] ${
                  channel.type === iface
                    ? "bg-[var(--bl-accent)] text-white"
                    : "text-[var(--bl-text)] hover:bg-white/[0.06]"
                }`}
              >
                {iface}
              </button>
            ))
          )}
        </div>
      </SubPanel>
    </div>
  );
}

export function Inspector() {
  const project = useProjectStore((s) => s.project);
  const selected = useProjectStore((s) => s.selected);

  const selectedPkg =
    selected?.kind === "package"
      ? project?.packages.find((p) => p.id === selected.id)
      : undefined;

  const selectedNodeInfo =
    selected?.kind === "node"
      ? (() => {
          const pkg = project?.packages.find((p) => p.id === selected.packageId);
          const node = pkg?.nodes.find((n) => n.id === selected.id);
          return pkg && node ? { pkgId: pkg.id, node } : undefined;
        })()
      : undefined;

  const selectedChannel =
    selected?.kind === "channel"
      ? project?.channels.find((c) => c.id === selected.id)
      : undefined;

  const activeCategory = selectedPkg
    ? "package"
    : selectedNodeInfo
      ? "node"
      : selectedChannel
        ? "channel"
        : "none";

  return (
    <aside className="bl-area flex w-[314px] shrink-0 select-none">
      {/* Blender Signature Vertical Properties Context Tab Gutter (`26px`) */}
      <div
        style={{ backgroundColor: "var(--bl-header-bg)" }}
        className="flex w-[26px] shrink-0 flex-col items-center gap-1 border-r border-[var(--bl-border-hard)] pt-8"
      >
        <span
          title="Package Properties"
          className={`flex h-[22px] w-[20px] items-center justify-center rounded-[3px] ${
            activeCategory === "package"
              ? "bg-[var(--bl-panel-bg)] text-[#ed9e5c]"
              : "text-[var(--bl-text-dim)]"
          }`}
        >
          <Box className="h-3.5 w-3.5" />
        </span>
        <span
          title="Node Properties"
          className={`flex h-[22px] w-[20px] items-center justify-center rounded-[3px] ${
            activeCategory === "node"
              ? "bg-[var(--bl-panel-bg)] text-[#63c763]"
              : "text-[var(--bl-text-dim)]"
          }`}
        >
          <Cpu className="h-3.5 w-3.5" />
        </span>
        <span
          title="Channel Properties"
          className={`flex h-[22px] w-[20px] items-center justify-center rounded-[3px] ${
            activeCategory === "channel"
              ? "bg-[var(--bl-panel-bg)] text-[#70b2ff]"
              : "text-[var(--bl-text-dim)]"
          }`}
        >
          <Radio className="h-3.5 w-3.5" />
        </span>
        <span
          title="Timers & Modifiers"
          className="flex h-[22px] w-[20px] items-center justify-center rounded-[3px] text-[var(--bl-text-dim)]"
        >
          <Clock className="h-3.5 w-3.5" />
        </span>
      </div>

      {/* Main Properties Pane */}
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="bl-area-header flex shrink-0 items-center gap-1.5 px-2.5">
          <Sliders className="h-3.5 w-3.5 text-[var(--bl-text-muted)]" />
          <span className="text-[11px] font-medium text-[var(--bl-text)]">
            Properties
          </span>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-2">
          {selectedPkg ? (
            <PackageInspector pkg={selectedPkg} />
          ) : selectedNodeInfo ? (
            <NodeInspector
              pkgId={selectedNodeInfo.pkgId}
              node={selectedNodeInfo.node}
            />
          ) : selectedChannel ? (
            <ChannelInspector channel={selectedChannel} />
          ) : (
            <div className="py-8 text-center text-[11px] text-[var(--bl-text-dim)]">
              Select a package, node, or channel in the Node Editor or Outliner.
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}
