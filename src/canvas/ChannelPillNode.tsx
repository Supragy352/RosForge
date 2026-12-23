import { memo } from "react";
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { AlertCircle, AlertTriangle } from "lucide-react";
import type { RosChannel } from "../bindings";
import {
  channelColorForType,
  channelKindLabel,
  socketShapeClass,
} from "./channelColors";

export interface ChannelPillData extends Record<string, unknown> {
  channel: RosChannel;
  hasError: boolean;
  hasWarning: boolean;
}

export type ChannelFlowNode = Node<ChannelPillData, "channelPill">;

/**
 * Blender Data-Bus / Named-Attribute Relay Node for ROS 2 Channels
 * (Topics, Services, Actions). Replaces rounded cartoon pills with a compact
 * matte `#282828` relay block, socket-colored header strip, and typed sockets.
 */
export const ChannelPillNode = memo(function ChannelPillNode({
  data,
  selected,
}: NodeProps<ChannelFlowNode>) {
  const { channel, hasError, hasWarning } = data;
  const accent = channelColorForType(channel.type);
  const shapeCls = socketShapeClass(channel.kind);

  const borderColor = selected
    ? "var(--bl-select)"
    : hasError
      ? "#d94a56"
      : "var(--bl-node-border)";

  return (
    <div
      style={{
        borderColor,
        boxShadow: selected
          ? "0 0 0 1px var(--bl-select), 0 6px 16px rgba(0, 0, 0, 0.48)"
          : "0 0 0 1px rgba(0, 0, 0, 0.4), 0 4px 12px rgba(0, 0, 0, 0.36)",
      }}
      className="relative min-w-[196px] max-w-[248px] rounded-[5px] border bg-[var(--bl-node-bg)] select-none"
    >
      {/* Top 2.5px data-type color bar */}
      <div
        style={{ backgroundColor: hasError ? "#d94a56" : accent }}
        className="h-[3px] w-full rounded-t-[4px] opacity-85"
      />

      <Handle
        id="in"
        type="target"
        position={Position.Left}
        title="Connect from node"
        style={{ backgroundColor: accent, left: -5 }}
        className={`!h-[10px] !w-[10px] !translate-x-0 !border-[1.5px] !border-[#141414] transition-transform hover:!scale-125 ${shapeCls}`}
      />
      <Handle
        id="out"
        type="source"
        position={Position.Right}
        title="Drag to node to subscribe/serve"
        style={{ backgroundColor: accent, right: -5 }}
        className={`!h-[10px] !w-[10px] !translate-x-0 !border-[1.5px] !border-[#141414] transition-transform hover:!scale-125 ${shapeCls}`}
      />

      <div className="px-2.5 py-1.5">
        <div className="flex items-center justify-between gap-1.5">
          <div className="flex min-w-0 items-center gap-1.5">
            <span
              style={{ color: accent }}
              className="shrink-0 font-mono text-[9px] font-semibold tracking-wider"
            >
              {channelKindLabel(channel.kind)}
            </span>
            <span className="truncate font-mono text-[11.5px] font-medium text-[var(--bl-text-hi)]">
              {channel.name}
            </span>
          </div>

          {hasError && (
            <AlertCircle className="h-3 w-3 shrink-0 text-[#ff6b78]" />
          )}
          {!hasError && hasWarning && (
            <AlertTriangle className="h-3 w-3 shrink-0 text-[#ffc14d]" />
          )}
        </div>

        <div className="mt-0.5 truncate font-mono text-[10px] text-[var(--bl-text-muted)]">
          {channel.type || "(no interface type)"}
        </div>
      </div>
    </div>
  );
});
