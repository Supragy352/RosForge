import { memo, useState } from "react";
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { AlertCircle, AlertTriangle, ChevronDown, ChevronRight, Code2 } from "lucide-react";
import type {
  Behavior,
  CodeLocation,
  PackageLang,
  PortKind,
  RosNode,
} from "../bindings";
import { behaviorLabel } from "../utils/behaviors";
import { channelColorForType } from "./channelColors";

export interface ResolvedPortSummary {
  id: string;
  kind: PortKind;
  channelName: string;
  interfaceType: string;
  origin: "ui" | "code";
  behavior?: Behavior | null;
  codeLocation?: CodeLocation | null;
}

export interface RosNodeCardData extends Record<string, unknown> {
  packageId: string;
  lang: PackageLang;
  node: RosNode;
  ports: ResolvedPortSummary[];
  hasError: boolean;
  hasWarning: boolean;
  isRunning?: boolean;
  /** Node seen in the live ROS graph (M6), not an editable project node. */
  live?: boolean;
  onOpenCodeLocation?: (loc: CodeLocation) => void;
}

export type RosFlowNode = Node<RosNodeCardData, "rosNode">;

const OUTGOING_KINDS = new Set<PortKind>(["pub", "srv_client", "action_client"]);

const PORT_ROLE_SHORT: Record<PortKind, string> = {
  pub: "pub",
  sub: "sub",
  srv_server: "srv",
  srv_client: "call",
  action_server: "act",
  action_client: "goal",
};

function portSocketClass(kind: PortKind): string {
  if (kind === "srv_server" || kind === "srv_client") {
    return "!rounded-[1.5px] rotate-45";
  }
  if (kind === "action_server" || kind === "action_client") {
    return "!rounded-[2px]";
  }
  return "!rounded-full";
}

/**
 * Blender `node_draw_basis`-inspired ROS 2 Node block:
 * - Matte `#303030` body (`--bl-node-bg`) with desaturated `nodeclass_*` header bar
 * - Crisp 1px border (`#ed5700` Blender orange when selected, zero blurry glow)
 * - Outputs at the top (right-aligned, edge-straddling sockets), inputs below
 *   (left-aligned, edge-straddling sockets), plus Blender virtual extension sockets
 *   (`id="in"` / `id="out"`) for wiring new connections.
 */
export const RosNodeCard = memo(function RosNodeCard({
  data,
  selected,
}: NodeProps<RosFlowNode>) {
  const {
    node,
    lang,
    ports,
    hasError,
    hasWarning,
    isRunning,
    live,
    onOpenCodeLocation,
  } = data;
  const [collapsed, setCollapsed] = useState(false);
  const isPy = lang === "python";
  const isHandwritten = !live && node.ownership === "handwritten";

  const outgoingPorts = ports.filter((p) => OUTGOING_KINDS.has(p.kind));
  const incomingPorts = ports.filter((p) => !OUTGOING_KINDS.has(p.kind));

  // Blender `userdef_default_theme.c` desaturated `nodeclass_*` header colors
  const headerBg = hasError
    ? "#5a242a" // nodeclass_output (alert crimson)
    : isRunning
      ? "#2b652b" // nodeclass_shader (running forest green)
      : isPy
        ? "#6b4c24" // nodeclass_texture (muted warm ochre for Python)
        : "#264e70"; // nodeclass_script/vector (muted steel blue for C++)

  const borderColor = selected
    ? "var(--bl-select)"
    : hasError
      ? "#d94a56"
      : isRunning
        ? "#4ea854"
        : "var(--bl-node-border)";

  return (
    <div
      style={{
        borderColor,
        boxShadow: selected
          ? "0 0 0 1px var(--bl-select), 0 8px 20px rgba(0, 0, 0, 0.5)"
          : "0 0 0 1px rgba(0, 0, 0, 0.42), 0 6px 16px rgba(0, 0, 0, 0.42)",
      }}
      className="relative w-[236px] rounded-[6px] border bg-[var(--bl-node-bg)] text-[var(--bl-text)] select-none"
    >
      {/* Blender Category Header (`NODE_DY` ~ 24px) */}
      <div
        style={{ backgroundColor: headerBg }}
        className={`flex h-[25px] items-center justify-between gap-1.5 px-2 text-[#f0f0f0] ${
          collapsed ? "rounded-[5px]" : "rounded-t-[5px] border-b border-black/35"
        }`}
      >
        <div className="flex min-w-0 items-center gap-1">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              setCollapsed((v) => !v);
            }}
            title={collapsed ? "Expand node sockets" : "Collapse node"}
            className="nodrag flex h-4 w-4 shrink-0 items-center justify-center rounded-sm text-white/75 hover:bg-white/10 hover:text-white"
          >
            {collapsed ? (
              <ChevronRight className="h-3 w-3" />
            ) : (
              <ChevronDown className="h-3 w-3" />
            )}
          </button>

          {isRunning && (
            <span
              title="Node process active"
              className="h-2 w-2 shrink-0 rounded-full bg-[#78f244] shadow-[0_0_4px_#78f244]"
            />
          )}

          <span
            className="truncate text-[11.5px] font-medium tracking-[0.01em]"
            style={{ textShadow: "0 1px 1px rgba(0, 0, 0, 0.55)" }}
          >
            {node.name}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {isHandwritten && (
            <span
              title="Handwritten node (source owned by user)"
              className="inline-flex items-center text-white/80"
            >
              <Code2 className="h-3 w-3" />
            </span>
          )}
          {hasError && (
            <span title="Validation error">
              <AlertCircle className="h-3 w-3 text-[#ff7b86]" />
            </span>
          )}
          {!hasError && hasWarning && (
            <span title="Validation warning">
              <AlertTriangle className="h-3 w-3 text-[#ffc14d]" />
            </span>
          )}
          {!live && (
            <span className="rounded-[2px] bg-black/30 px-1 py-[1px] font-mono text-[9px] font-semibold tracking-tight text-white/85">
              {isPy ? "PY" : "C++"}
            </span>
          )}
        </div>
      </div>

      {collapsed ? (
        /* Keep default handles mounted when collapsed so React Flow edges remain attached */
        <>
          <Handle
            id="in"
            type="target"
            position={Position.Left}
            className="!h-2.5 !w-2.5 !border !border-[#141414] !bg-[#7a7a7a]"
          />
          <Handle
            id="out"
            type="source"
            position={Position.Right}
            className="!h-2.5 !w-2.5 !border !border-[#141414] !bg-[#7a7a7a]"
          />
        </>
      ) : (
        <div className="py-1">
          {/* Outgoing Sockets (Blender places outputs at the top, right-aligned) */}
          {outgoingPorts.map((p) => {
            const color = channelColorForType(p.interfaceType);
            const beh = behaviorLabel(p.behavior);
            const locHint = p.codeLocation
              ? `${p.codeLocation.file}:${p.codeLocation.line} (double-click to open in editor)`
              : undefined;
            return (
              <div
                key={p.id}
                onDoubleClick={(e) => {
                  if (p.codeLocation && onOpenCodeLocation) {
                    e.stopPropagation();
                    onOpenCodeLocation(p.codeLocation);
                  }
                }}
                title={locHint}
                className={`relative flex h-[21px] items-center justify-end gap-1.5 px-2.5 hover:bg-white/[0.03] ${
                  p.codeLocation ? "cursor-pointer" : ""
                }`}
              >
                {p.origin === "code" && (
                  <span
                    title={
                      locHint ??
                      "Parsed from source code (origin: code)"
                    }
                    className="rounded-[2px] bg-black/25 px-1 font-mono text-[9px] text-[#70b2ff]"
                  >
                    &lt;/&gt;
                  </span>
                )}
                {beh && (
                  <span className="rounded-[2px] bg-black/25 px-1 font-mono text-[9px] text-[#9ec3ff]">
                    {beh}
                  </span>
                )}
                <span className="font-mono text-[9.5px] uppercase text-[var(--bl-text-dim)]">
                  {PORT_ROLE_SHORT[p.kind]}
                </span>
                <span className="truncate font-mono text-[11px] text-[var(--bl-text)]">
                  {p.channelName}
                </span>
                <Handle
                  id={`out:${p.id}`}
                  type="source"
                  isConnectable={!isHandwritten}
                  position={Position.Right}
                  title={`${p.kind}: ${p.channelName} (${p.interfaceType})`}
                  style={{
                    backgroundColor: color,
                    right: -5,
                  }}
                  className={`!h-[10px] !w-[10px] !translate-x-0 !border-[1.5px] !border-[#141414] transition-transform hover:!scale-125 ${portSocketClass(
                    p.kind
                  )}`}
                />
              </div>
            );
          })}

          {/* Incoming Sockets (left-aligned below outputs, just like Blender) */}
          {incomingPorts.map((p) => {
            const color = channelColorForType(p.interfaceType);
            const beh = behaviorLabel(p.behavior);
            const locHint = p.codeLocation
              ? `${p.codeLocation.file}:${p.codeLocation.line} (double-click to open in editor)`
              : undefined;
            return (
              <div
                key={p.id}
                onDoubleClick={(e) => {
                  if (p.codeLocation && onOpenCodeLocation) {
                    e.stopPropagation();
                    onOpenCodeLocation(p.codeLocation);
                  }
                }}
                title={locHint}
                className={`relative flex h-[21px] items-center justify-between gap-1.5 px-2.5 hover:bg-white/[0.03] ${
                  p.codeLocation ? "cursor-pointer" : ""
                }`}
              >
                <Handle
                  id={`in:${p.id}`}
                  type="target"
                  isConnectable={!isHandwritten}
                  position={Position.Left}
                  title={`${p.kind}: ${p.channelName} (${p.interfaceType})`}
                  style={{
                    backgroundColor: color,
                    left: -5,
                  }}
                  className={`!h-[10px] !w-[10px] !translate-x-0 !border-[1.5px] !border-[#141414] transition-transform hover:!scale-125 ${portSocketClass(
                    p.kind
                  )}`}
                />
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="truncate font-mono text-[11px] text-[var(--bl-text)]">
                    {p.channelName}
                  </span>
                  <span className="shrink-0 font-mono text-[9.5px] uppercase text-[var(--bl-text-dim)]">
                    {PORT_ROLE_SHORT[p.kind]}
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  {beh && (
                    <span className="rounded-[2px] bg-black/25 px-1 font-mono text-[9px] text-[#9ec3ff]">
                      {beh}
                    </span>
                  )}
                  {p.origin === "code" && (
                    <span
                      title={
                        locHint ??
                        "Parsed from source code (origin: code)"
                      }
                      className="rounded-[2px] bg-black/25 px-1 font-mono text-[9px] text-[#70b2ff]"
                    >
                      &lt;/&gt;
                    </span>
                  )}
                </div>
              </div>
            );
          })}

          {/* Blender Virtual Extension Sockets (disabled with explanatory tooltip on handwritten nodes per F4.5) */}
          {live ? null : isHandwritten ? (
            <div
              title="Handwritten node: ports, parameters, and timers are parsed from source code. Edit the source file to change structure."
              className="relative mt-0.5 flex h-[20px] items-center justify-center gap-1 px-2.5 font-mono text-[9.5px] text-[var(--bl-text-dim)]"
            >
              <span>&lt;/&gt;</span>
              <span>handwritten (edit in code)</span>
            </div>
          ) : (
            <div className="relative mt-0.5 flex h-[20px] items-center justify-between px-2.5 text-[10px] text-[var(--bl-text-dim)]">
              <Handle
                id="in"
                type="target"
                position={Position.Left}
                title="Connect from Topic, Service, or Action"
                style={{ left: -5 }}
                className="!h-[9px] !w-[9px] !translate-x-0 !rounded-full !border-[1.5px] !border-[#808080] !bg-[#232323] transition-transform hover:!scale-125 hover:!border-white"
              />
              <span className="font-mono text-[9.5px]">in</span>
              <span className="font-mono text-[9.5px]">out</span>
              <Handle
                id="out"
                type="source"
                position={Position.Right}
                title="Drag to Topic/Service/Action (or drop on canvas to create Topic)"
                style={{ right: -5 }}
                className="!h-[9px] !w-[9px] !translate-x-0 !rounded-full !border-[1.5px] !border-[#808080] !bg-[#232323] transition-transform hover:!scale-125 hover:!border-white"
              />
            </div>
          )}

          {/* Blender recessed value boxes for Namespace / Params / Timers */}
          {(node.namespace ||
            node.params.length > 0 ||
            node.timers.length > 0) && (
            <div className="mt-1 space-y-[3px] border-t border-black/20 px-2 pt-1.5 pb-0.5">
              {node.namespace && (
                <div className="flex items-center justify-between rounded-[3px] bg-[var(--bl-node-inset)] px-2 py-[2px] text-[10px]">
                  <span className="text-[var(--bl-text-muted)]">Namespace</span>
                  <span className="truncate font-mono text-[var(--bl-text)]">
                    {node.namespace}
                  </span>
                </div>
              )}
              <div className="grid grid-cols-2 gap-1">
                <div className="flex items-center justify-between rounded-[3px] bg-[var(--bl-node-inset)] px-1.5 py-[2px] text-[10px]">
                  <span className="text-[var(--bl-text-muted)]">Params</span>
                  <span className="font-mono text-[var(--bl-text)]">
                    {node.params.length}
                  </span>
                </div>
                <div className="flex items-center justify-between rounded-[3px] bg-[var(--bl-node-inset)] px-1.5 py-[2px] text-[10px]">
                  <span className="text-[var(--bl-text-muted)]">Timers</span>
                  <span className="font-mono text-[var(--bl-text)]">
                    {node.timers.length}
                  </span>
                </div>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
});
