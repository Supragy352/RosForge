import { memo } from "react";
import { type Node, type NodeProps, NodeResizer } from "@xyflow/react";
import { Plus } from "lucide-react";
import type { PackageLang } from "../bindings";

export interface PackageGroupData extends Record<string, unknown> {
  packageId: string;
  name: string;
  lang: PackageLang;
  nodeCount: number;
  hasError: boolean;
  expandLeft?: number;
  expandTop?: number;
  onQuickAddNode: (pkgId: string) => void;
  /** Live/ghost containers (M6): no build type, no add button. */
  readOnly?: boolean;
}

export type PackageFlowNode = Node<PackageGroupData, "packageGroup">;

/**
 * Blender `NodeFrame`-style container for ROS 2 Packages (`ament_python` / `ament_cmake`):
 * Subtle translucent matte backdrop, crisp 1px solid hairline border (orange when selected),
 * and understated top frame title bar.
 */
export const PackageGroupNode = memo(function PackageGroupNode({
  data,
  selected,
}: NodeProps<PackageFlowNode>) {
  const isPy = data.lang === "python";
  const expandLeft = data.expandLeft ?? 0;
  const expandTop = data.expandTop ?? 0;

  const borderColor = selected
    ? "var(--bl-select)"
    : data.hasError
      ? "#c9404c"
      : "var(--bl-frame-border)";

  return (
    <div
      style={{
        marginLeft: expandLeft ? -expandLeft : undefined,
        marginTop: expandTop ? -expandTop : undefined,
        width: expandLeft ? `calc(100% + ${expandLeft}px)` : "100%",
        height: expandTop ? `calc(100% + ${expandTop}px)` : "100%",
        backgroundColor: "var(--bl-frame-bg)",
        borderColor,
        boxShadow: selected ? "0 0 0 1px var(--bl-select)" : "inset 0 1px 0 rgba(255,255,255,0.03)",
      }}
      className="rounded-[6px] border select-none"
    >
      <NodeResizer
        minWidth={286}
        minHeight={180}
        isVisible={selected}
        lineClassName="!border-[var(--bl-select)]"
        handleClassName="!h-2 !w-2 !rounded-[1px] !bg-[var(--bl-select)] !border-[#111111]"
      />
      <div className="flex h-[28px] items-center justify-between gap-2 rounded-t-[5px] border-b border-black/20 bg-black/15 px-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <span
            className="h-2 w-2 shrink-0 rounded-[2px]"
            style={{ backgroundColor: isPy ? "#b38340" : "#4b82b8" }}
          />
          <span className="truncate font-mono text-[11.5px] font-medium text-[var(--bl-text)]">
            {data.name}
          </span>
          {!data.readOnly && (
            <span className="font-mono text-[10px] text-[var(--bl-text-dim)]">
              {isPy ? "ament_python" : "ament_cmake"}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <span className="font-mono text-[10px] text-[var(--bl-text-dim)]">
            {data.nodeCount}
          </span>
          {!data.readOnly && (
            <button
              type="button"
              title="Add ROS node to package"
              onClick={(e) => {
                e.stopPropagation();
                data.onQuickAddNode(data.packageId);
              }}
              className="nodrag inline-flex h-[18px] items-center gap-0.5 rounded-[2px] border border-[var(--bl-btn-border)] bg-[var(--bl-btn-bg)] px-1.5 text-[10px] text-[var(--bl-text)] hover:bg-[var(--bl-accent)] hover:text-white"
            >
              <Plus className="h-2.5 w-2.5" />
              Node
            </button>
          )}
        </div>
      </div>
    </div>
  );
});
