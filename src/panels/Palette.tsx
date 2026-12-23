import { useState, type DragEvent } from "react";
import {
  Box,
  ChevronDown,
  ChevronRight,
  Cpu,
  Layers,
  Radio,
  Wrench,
  Zap,
} from "lucide-react";
import { channelColorForType } from "../canvas/channelColors";
import { useProjectStore } from "../store/useProjectStore";

const PALETTE_GROUPS = [
  {
    title: "Containers",
    items: [
      {
        id: "package_python",
        label: "Python Package",
        hint: "py",
        icon: Box,
        dot: "#b38340",
      },
      {
        id: "package_cpp",
        label: "C++ Package",
        hint: "cpp",
        icon: Box,
        dot: "#4b82b8",
      },
    ],
  },
  {
    title: "Nodes & Channels",
    items: [
      {
        id: "node",
        label: "ROS Node",
        hint: "N",
        icon: Cpu,
        dot: "#63c763",
      },
      {
        id: "topic",
        label: "Topic",
        hint: "T",
        icon: Radio,
        dot: "#70b2ff",
      },
      {
        id: "service",
        label: "Service",
        hint: "srv",
        icon: Wrench,
        dot: "#cca6d6",
      },
      {
        id: "action",
        label: "Action",
        hint: "act",
        icon: Zap,
        dot: "#00d6a3",
      },
    ],
  },
] as const;

export function Palette() {
  const project = useProjectStore((s) => s.project);
  const selected = useProjectStore((s) => s.selected);
  const setSelected = useProjectStore((s) => s.setSelected);
  const requestFocusTarget = useProjectStore((s) => s.requestFocusTarget);
  const addPackage = useProjectStore((s) => s.addPackage);
  const addNode = useProjectStore((s) => s.addNode);
  const addChannel = useProjectStore((s) => s.addChannel);

  const [addOpen, setAddOpen] = useState(true);
  const [outlinerOpen, setOutlinerOpen] = useState(true);

  const onDragStart = (e: DragEvent, itemId: string) => {
    e.dataTransfer.setData("application/rosforge-item", itemId);
    e.dataTransfer.effectAllowed = "move";
  };

  const handleQuickClick = (itemId: string) => {
    if (!project) return;
    if (itemId === "package_python") addPackage("python");
    else if (itemId === "package_cpp") addPackage("cpp");
    else if (itemId === "node") {
      const targetPkgId =
        selected?.kind === "package"
          ? selected.id
          : selected?.kind === "node"
            ? selected.packageId
            : project.packages[0]?.id ?? addPackage("python");
      if (targetPkgId) addNode(targetPkgId);
    } else if (itemId === "topic" || itemId === "service" || itemId === "action") {
      addChannel(itemId);
    }
  };

  return (
    <aside className="bl-area flex w-[212px] shrink-0 flex-col select-none">
      {/* Blender Editor Area Header */}
      <div className="bl-area-header flex shrink-0 items-center justify-between px-2.5">
        <div className="flex items-center gap-1.5">
          <Layers className="h-3.5 w-3.5 text-[var(--bl-text-muted)]" />
          <span className="text-[11px] font-medium text-[var(--bl-text)]">
            Outliner
          </span>
        </div>
        <span className="font-mono text-[9.5px] text-[var(--bl-text-dim)]">
          Shift+A
        </span>
      </div>

      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto p-1.5 space-y-1.5">
        {/* Add Shelf Subpanel */}
        <div className="bl-subpanel overflow-hidden">
          <button
            type="button"
            onClick={() => setAddOpen((v) => !v)}
            className="flex h-[22px] w-full items-center gap-1 bg-[var(--bl-subpanel-header)] px-2 text-left text-[11px] font-medium text-[var(--bl-text)]"
          >
            {addOpen ? (
              <ChevronDown className="h-3 w-3 text-[var(--bl-text-muted)]" />
            ) : (
              <ChevronRight className="h-3 w-3 text-[var(--bl-text-muted)]" />
            )}
            <span>Add Nodes</span>
          </button>

          {addOpen && (
            <div className="space-y-1.5 p-1.5">
              {PALETTE_GROUPS.map((grp) => (
                <div key={grp.title} className="space-y-[2px]">
                  <div className="px-1 text-[9.5px] font-medium text-[var(--bl-text-dim)]">
                    {grp.title}
                  </div>
                  {grp.items.map((item) => {
                    const Icon = item.icon;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        draggable={Boolean(project)}
                        disabled={!project}
                        onDragStart={(e) => onDragStart(e, item.id)}
                        onClick={() => handleQuickClick(item.id)}
                        className="flex h-[22px] w-full items-center justify-between rounded-[2px] border border-transparent bg-[var(--bl-input-bg)] px-2 text-left text-[11px] text-[var(--bl-text)] hover:border-[var(--bl-input-border)] hover:bg-[var(--bl-btn-bg)] disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        <span className="flex items-center gap-1.5">
                          <span
                            style={{ backgroundColor: item.dot }}
                            className="h-2 w-2 shrink-0 rounded-full"
                          />
                          <Icon className="h-3 w-3 text-[var(--bl-text-muted)]" />
                          <span>{item.label}</span>
                        </span>
                        <span className="font-mono text-[9.5px] text-[var(--bl-text-dim)]">
                          {item.hint}
                        </span>
                      </button>
                    );
                  })}
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Blender Outliner Scene Hierarchy */}
        <div className="bl-subpanel flex min-h-0 flex-1 flex-col overflow-hidden">
          <button
            type="button"
            onClick={() => setOutlinerOpen((v) => !v)}
            className="flex h-[22px] shrink-0 items-center gap-1 bg-[var(--bl-subpanel-header)] px-2 text-left text-[11px] font-medium text-[var(--bl-text)]"
          >
            {outlinerOpen ? (
              <ChevronDown className="h-3 w-3 text-[var(--bl-text-muted)]" />
            ) : (
              <ChevronRight className="h-3 w-3 text-[var(--bl-text-muted)]" />
            )}
            <span>Scene Tree</span>
          </button>

          {outlinerOpen && (
            <div className="flex-1 overflow-y-auto bg-[var(--bl-input-bg)] py-1 text-[11px]">
              {!project ? (
                <div className="px-2.5 py-2 text-[10.5px] text-[var(--bl-text-dim)]">
                  No workspace loaded
                </div>
              ) : (
                <div className="space-y-1.5">
                  <div>
                    <div className="px-2 py-0.5 text-[9.5px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                      Packages ({project.packages.length})
                    </div>
                    {project.packages.map((pkg) => {
                      const pkgSel = selected?.id === pkg.id;
                      return (
                        <div key={pkg.id}>
                          <button
                            type="button"
                            onClick={() => {
                              setSelected({ kind: "package", id: pkg.id });
                              requestFocusTarget(pkg.id);
                            }}
                            className={`flex h-[20px] w-full items-center justify-between px-2 text-left font-mono text-[11px] ${
                              pkgSel
                                ? "bg-[var(--bl-accent)] text-white"
                                : "text-[var(--bl-text)] hover:bg-white/[0.05]"
                            }`}
                          >
                            <span className="flex min-w-0 items-center gap-1.5">
                              <span
                                className="h-2 w-2 shrink-0 rounded-[1px]"
                                style={{
                                  backgroundColor:
                                    pkg.lang === "python" ? "#b38340" : "#4b82b8",
                                }}
                              />
                              <span className="truncate">{pkg.name}</span>
                            </span>
                            <span className="text-[9px] uppercase opacity-65">
                              {pkg.lang === "python" ? "py" : "cpp"}
                            </span>
                          </button>

                          {pkg.nodes.map((node) => {
                            const nodeSel = selected?.id === node.id;
                            return (
                              <button
                                key={node.id}
                                type="button"
                                onClick={() => {
                                  setSelected({
                                    kind: "node",
                                    id: node.id,
                                    packageId: pkg.id,
                                  });
                                  requestFocusTarget(node.id);
                                }}
                                className={`flex h-[19px] w-full items-center gap-1.5 pl-5 pr-2 text-left font-mono text-[10.5px] ${
                                  nodeSel
                                    ? "bg-[var(--bl-accent)] text-white"
                                    : "text-[var(--bl-text-muted)] hover:bg-white/[0.05] hover:text-[var(--bl-text)]"
                                }`}
                              >
                                <Cpu className="h-2.5 w-2.5 shrink-0 opacity-70" />
                                <span className="truncate">{node.name}</span>
                              </button>
                            );
                          })}
                        </div>
                      );
                    })}
                  </div>

                  <div>
                    <div className="px-2 py-0.5 text-[9.5px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                      Channels ({project.channels.length})
                    </div>
                    {project.channels.map((ch) => {
                      const chSel = selected?.id === ch.id;
                      return (
                        <button
                          key={ch.id}
                          type="button"
                          onClick={() => {
                            setSelected({ kind: "channel", id: ch.id });
                            requestFocusTarget(ch.id);
                          }}
                          className={`flex h-[20px] w-full items-center gap-1.5 px-2 text-left font-mono text-[10.5px] ${
                            chSel
                              ? "bg-[var(--bl-accent)] text-white"
                              : "text-[var(--bl-text-muted)] hover:bg-white/[0.05] hover:text-[var(--bl-text)]"
                          }`}
                        >
                          <span
                            className="h-2 w-2 shrink-0 rounded-full"
                            style={{
                              backgroundColor: channelColorForType(ch.type),
                            }}
                          />
                          <span className="truncate">{ch.name}</span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}
