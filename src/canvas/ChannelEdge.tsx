import { memo } from "react";
import {
  EdgeLabelRenderer,
  getBezierPath,
  type Edge,
  type EdgeProps,
} from "@xyflow/react";

export interface ChannelEdgeData extends Record<string, unknown> {
  label: string;
  color: string;
  dashed?: boolean;
}

export type ChannelFlowEdge = Edge<ChannelEdgeData, "channelEdge">;

/**
 * Blender `node_draw_link_bezier`-style dual-pass Bezier noodle:
 * 1. Dark outer backing stroke (`TH_WIRE` = `#111111`) for clean crossing separation
 * 2. Socket-colored inner wire (`TH_WIRE_INNER`), highlighted bright on selection,
 *    dashed for Action channels (matching Blender Geometry Nodes field links).
 */
export const ChannelEdge = memo(function ChannelEdge({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  data,
  selected,
}: EdgeProps<ChannelFlowEdge>) {
  const [edgePath, labelX, labelY] = getBezierPath({
    sourceX,
    sourceY,
    sourcePosition,
    targetX,
    targetY,
    targetPosition,
    curvature: 0.32,
  });

  const color = data?.color ?? "#a1a1a1";
  const label = data?.label ?? "";
  const dashed = Boolean(data?.dashed);
  const strokeColor = selected ? "var(--bl-active)" : color;

  return (
    <>
      {/* Transparent wide hit area for easy wire clicking/deletion */}
      <path
        d={edgePath}
        fill="none"
        stroke="transparent"
        strokeWidth={16}
        className="react-flow__edge-interaction"
      />
      {/* Pass 1: Blender TH_WIRE dark backing outline */}
      <path
        d={edgePath}
        fill="none"
        stroke="var(--bl-wire-outline)"
        strokeWidth={selected ? 4.8 : 3.8}
        strokeLinecap="round"
        strokeDasharray={dashed ? "7 5" : undefined}
        style={{ opacity: 0.85 }}
      />
      {/* Pass 2: Socket-colored inner wire */}
      <path
        id={id}
        d={edgePath}
        fill="none"
        stroke={strokeColor}
        strokeWidth={selected ? 2.6 : 1.9}
        strokeLinecap="round"
        strokeDasharray={dashed ? "7 5" : undefined}
      />
      {label && (
        <EdgeLabelRenderer>
          <div
            style={{
              position: "absolute",
              transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
              pointerEvents: "all",
              borderColor: selected ? "var(--bl-select)" : "rgba(255,255,255,0.1)",
              color: selected ? "#ffffff" : "var(--bl-text-muted)",
            }}
            className={`nodrag nopan rounded-[3px] border px-1 py-[1px] font-mono text-[9px] leading-tight select-none ${
              selected
                ? "bg-[var(--bl-select)]"
                : "bg-[var(--bl-header-bg)]/90"
            }`}
          >
            {label}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
});
