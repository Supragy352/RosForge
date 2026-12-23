import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  Hammer,
  Info,
  Play,
  RotateCcw,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { useProjectStore } from "../store/useProjectStore";
import { useRunnerStore, type StreamLine } from "../store/useRunnerStore";
import { parseAnsi } from "../utils/ansi";

function AnsiLine({ entry }: { entry: StreamLine }) {
  const segments = useMemo(() => parseAnsi(entry.line), [entry.line]);
  const fallbackColor =
    entry.stream === "system"
      ? "text-[#71a8ff]"
      : entry.stream === "stderr"
        ? "text-[#ff7b86]"
        : "text-[var(--bl-text)]";

  return (
    <div className={`whitespace-pre-wrap break-all leading-[1.45] ${fallbackColor}`}>
      {segments.map((seg, idx) => (
        <span key={idx} className={seg.className}>
          {seg.text}
        </span>
      ))}
    </div>
  );
}

const LOG_LEVELS = ["ALL", "INFO", "WARN", "ERROR", "DEBUG", "FATAL"] as const;

export function BottomPanel() {
  const project = useProjectStore((s) => s.project);
  const validationDiagnostics = useProjectStore((s) => s.diagnostics);
  const outputLog = useProjectStore((s) => s.outputLog);
  const bottomTab = useProjectStore((s) => s.bottomTab);
  const bottomPanelOpen = useProjectStore((s) => s.bottomPanelOpen);
  const setBottomTab = useProjectStore((s) => s.setBottomTab);
  const setBottomPanelOpen = useProjectStore((s) => s.setBottomPanelOpen);
  const setSelected = useProjectStore((s) => s.setSelected);
  const requestFocusTarget = useProjectStore((s) => s.requestFocusTarget);

  const building = useRunnerStore((s) => s.building);
  const buildLines = useRunnerStore((s) => s.buildLines);
  const buildDiagnostics = useRunnerStore((s) => s.buildDiagnostics);
  const lastBuild = useRunnerStore((s) => s.lastBuild);
  const cancelBuild = useRunnerStore((s) => s.cancelBuild);
  const clearBuildLogs = useRunnerStore((s) => s.clearBuildLogs);

  const runs = useRunnerStore((s) => s.runs);
  const activeRunId = useRunnerStore((s) => s.activeRunId);
  const setActiveRunId = useRunnerStore((s) => s.setActiveRunId);
  const stopRun = useRunnerStore((s) => s.stopRun);
  const restartRun = useRunnerStore((s) => s.restartRun);
  const closeRunTab = useRunnerStore((s) => s.closeRunTab);
  const clearRunLogs = useRunnerStore((s) => s.clearRunLogs);
  const openInEditor = useRunnerStore((s) => s.openInEditor);

  const [nodeFilter, setNodeFilter] = useState<string>("ALL");
  const [levelFilter, setLevelFilter] = useState<string>("ALL");

  const scrollRef = useRef<HTMLDivElement | null>(null);

  const allDiagnostics = useMemo(
    () => [...buildDiagnostics, ...validationDiagnostics],
    [buildDiagnostics, validationDiagnostics]
  );

  const errorCount = allDiagnostics.filter((d) => d.severity === "error").length;
  const warningCount = allDiagnostics.filter((d) => d.severity === "warning").length;
  const activeRunningCount = runs.filter((r) => r.status === "running").length;

  const activeRun = useMemo(
    () => runs.find((r) => r.runId === activeRunId) ?? runs[runs.length - 1] ?? null,
    [runs, activeRunId]
  );

  const availableNodePrefixes = useMemo(() => {
    if (!activeRun) return [];
    const set = new Set<string>();
    for (const l of activeRun.lines) {
      if (l.nodePrefix) set.add(l.nodePrefix);
    }
    return Array.from(set).sort();
  }, [activeRun]);

  const filteredRunLines = useMemo(() => {
    if (!activeRun) return [];
    return activeRun.lines.filter((l) => {
      if (l.stream === "system") return true;
      if (nodeFilter !== "ALL" && l.nodePrefix !== nodeFilter) return false;
      if (levelFilter !== "ALL" && l.level !== levelFilter) return false;
      return true;
    });
  }, [activeRun, nodeFilter, levelFilter]);

  useEffect(() => {
    setNodeFilter("ALL");
    setLevelFilter("ALL");
  }, [activeRun?.runId]);

  useEffect(() => {
    if (!bottomPanelOpen) return;
    if (bottomTab === "build" || bottomTab === "run") {
      const el = scrollRef.current;
      if (el) {
        el.scrollTop = el.scrollHeight;
      }
    }
  }, [bottomPanelOpen, bottomTab, buildLines.length, filteredRunLines.length]);

  const selectDiagnosticTarget = (
    targetId?: string | null,
    file?: string | null,
    line?: number | null
  ) => {
    if (file) {
      void openInEditor(file, line ?? 1);
      return;
    }
    if (!targetId || !project) return;
    if (project.channels.some((c) => c.id === targetId)) {
      setSelected({ kind: "channel", id: targetId });
      requestFocusTarget(targetId);
      return;
    }
    for (const pkg of project.packages) {
      if (pkg.id === targetId) {
        setSelected({ kind: "package", id: pkg.id });
        requestFocusTarget(pkg.id);
        return;
      }
      for (const node of pkg.nodes) {
        if (
          node.id === targetId ||
          node.ports.some((pt) => pt.id === targetId) ||
          node.params.some((pr) => pr.id === targetId) ||
          node.timers.some((t) => t.id === targetId)
        ) {
          setSelected({ kind: "node", id: node.id, packageId: pkg.id });
          requestFocusTarget(node.id);
          return;
        }
      }
    }
  };

  const tabClass = (active: boolean, pos: "first" | "mid" | "last") => {
    const rounding =
      pos === "first"
        ? "rounded-l-[3px]"
        : pos === "last"
          ? "rounded-r-[3px] border-l-0"
          : "border-l-0";
    return `inline-flex h-[20px] items-center gap-1.5 border border-[var(--bl-btn-border)] px-2.5 text-[11px] font-medium transition-colors ${rounding} ${
      active && bottomPanelOpen
        ? "bg-[var(--bl-accent)] text-white"
        : "bg-[var(--bl-btn-bg)] text-[var(--bl-text-muted)] hover:bg-[var(--bl-btn-hover)] hover:text-[var(--bl-text-hi)]"
    }`;
  };

  return (
    <section
      className={`bl-area flex shrink-0 flex-col ${
        bottomPanelOpen ? "h-52" : "h-[28px]"
      }`}
    >
      {/* Blender Console / Info Area Header */}
      <div className="bl-area-header flex shrink-0 items-center justify-between px-2">
        <div className="inline-flex items-center">
          <button
            type="button"
            onClick={() => {
              setBottomPanelOpen(true);
              setBottomTab("problems");
            }}
            className={tabClass(bottomTab === "problems", "first")}
          >
            <span>Problems</span>
            {errorCount > 0 && (
              <span className="rounded-[2px] bg-[#b83244] px-1 font-mono text-[9.5px] font-bold text-white">
                {errorCount}
              </span>
            )}
            {warningCount > 0 && (
              <span className="rounded-[2px] bg-[#a36b16] px-1 font-mono text-[9.5px] font-bold text-white">
                {warningCount}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => {
              setBottomPanelOpen(true);
              setBottomTab("build");
            }}
            className={tabClass(bottomTab === "build", "mid")}
          >
            <Hammer className="h-3 w-3" />
            <span>Build</span>
            {building ? (
              <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-[#ffa028]" />
            ) : lastBuild ? (
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  lastBuild.success
                    ? "bg-[#78f244]"
                    : lastBuild.cancelled
                      ? "bg-[#ffa028]"
                      : "bg-[#ff4d64]"
                }`}
              />
            ) : null}
          </button>

          <button
            type="button"
            onClick={() => {
              setBottomPanelOpen(true);
              setBottomTab("run");
            }}
            className={tabClass(bottomTab === "run", "mid")}
          >
            <Play className="h-3 w-3" />
            <span>Run</span>
            {activeRunningCount > 0 && (
              <span className="rounded-[2px] bg-[#2e6b31] px-1 font-mono text-[9.5px] font-bold text-[#78f244]">
                {activeRunningCount}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => {
              setBottomPanelOpen(true);
              setBottomTab("output");
            }}
            className={tabClass(bottomTab === "output", "last")}
          >
            <Terminal className="h-3 w-3" />
            <span>Info</span>
          </button>
        </div>

        <div className="flex items-center gap-1.5">
          {bottomPanelOpen && bottomTab === "build" && (
            <>
              {building && (
                <button
                  type="button"
                  onClick={() => void cancelBuild()}
                  className="bl-btn !h-[20px] !border-[#9e3340] !bg-[#4f1f26] !text-[#ff9aa3]"
                >
                  <Square className="h-2.5 w-2.5 fill-current" />
                  Cancel (SIGINT)
                </button>
              )}
              {buildLines.length > 0 && !building && (
                <button
                  type="button"
                  onClick={clearBuildLogs}
                  title="Clear build log"
                  className="bl-btn !h-[20px] !px-1.5"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              )}
            </>
          )}

          {bottomPanelOpen && bottomTab === "run" && activeRun && (
            <div className="flex items-center gap-1">
              {availableNodePrefixes.length > 0 && (
                <select
                  value={nodeFilter}
                  onChange={(e) => setNodeFilter(e.target.value)}
                  title="Filter by node prefix"
                  className="bl-input !h-[20px] !w-auto !py-0 font-mono !text-[10px]"
                >
                  <option value="ALL">All nodes</option>
                  {availableNodePrefixes.map((p) => (
                    <option key={p} value={p}>
                      [{p}]
                    </option>
                  ))}
                </select>
              )}
              <select
                value={levelFilter}
                onChange={(e) => setLevelFilter(e.target.value)}
                title="Filter by ROS log level"
                className="bl-input !h-[20px] !w-auto !py-0 font-mono !text-[10px]"
              >
                {LOG_LEVELS.map((lvl) => (
                  <option key={lvl} value={lvl}>
                    {lvl === "ALL" ? "All levels" : lvl}
                  </option>
                ))}
              </select>

              {activeRun.status === "running" && (
                <button
                  type="button"
                  onClick={() => void stopRun(activeRun.runId)}
                  className="bl-btn !h-[20px] !border-[#9e3340] !bg-[#4f1f26] !text-[#ff9aa3]"
                >
                  <Square className="h-2.5 w-2.5 fill-current" />
                  Stop
                </button>
              )}
              <button
                type="button"
                disabled={building}
                onClick={() => void restartRun(activeRun.runId)}
                title="Restart this run"
                className="bl-btn !h-[20px]"
              >
                <RotateCcw className="h-2.5 w-2.5" />
                Restart
              </button>
              <button
                type="button"
                onClick={() => clearRunLogs(activeRun.runId)}
                title="Clear run output"
                className="bl-btn !h-[20px] !px-1.5"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            </div>
          )}

          <button
            type="button"
            onClick={() => setBottomPanelOpen(!bottomPanelOpen)}
            title={bottomPanelOpen ? "Collapse console" : "Expand console"}
            className="bl-btn !h-[20px] !px-1.5"
          >
            {bottomPanelOpen ? (
              <ChevronDown className="h-3 w-3" />
            ) : (
              <ChevronUp className="h-3 w-3" />
            )}
          </button>
        </div>
      </div>

      {/* Per-run session tabs */}
      {bottomPanelOpen && bottomTab === "run" && runs.length > 0 && (
        <div className="flex shrink-0 items-center gap-1 overflow-x-auto border-b border-[var(--bl-border-hard)] bg-[var(--bl-panel-bg)] px-2 py-1">
          {runs.map((session) => {
            const isActive = activeRun?.runId === session.runId;
            return (
              <div
                key={session.runId}
                className={`inline-flex h-[20px] items-center gap-1.5 rounded-[3px] border px-2 text-[10.5px] ${
                  isActive
                    ? "border-[var(--bl-accent)] bg-[var(--bl-accent)]/25 text-[var(--bl-text-hi)]"
                    : "border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] text-[var(--bl-text-muted)]"
                }`}
              >
                <button
                  type="button"
                  onClick={() => setActiveRunId(session.runId)}
                  className="inline-flex items-center gap-1.5"
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      session.status === "running"
                        ? "animate-pulse bg-[#78f244]"
                        : session.status === "failed"
                          ? "bg-[#ff4d64]"
                          : "bg-[#808080]"
                    }`}
                  />
                  <span className="max-w-[180px] truncate font-mono">
                    {session.label}
                  </span>
                </button>
                <button
                  type="button"
                  onClick={() => closeRunTab(session.runId)}
                  title="Close run tab"
                  className="rounded-[2px] p-0.5 opacity-65 hover:opacity-100"
                >
                  <X className="h-2.5 w-2.5" />
                </button>
              </div>
            );
          })}
        </div>
      )}

      {bottomPanelOpen && (
        <div
          ref={scrollRef}
          style={{ backgroundColor: "var(--bl-console-bg)" }}
          className="min-h-0 flex-1 overflow-y-auto px-2 py-1.5 text-[11px]"
        >
          {bottomTab === "problems" ? (
            allDiagnostics.length === 0 ? (
              <div className="px-2 py-2 font-mono text-[11px] text-[var(--bl-text-dim)]">
                0 diagnostics in workspace.
              </div>
            ) : (
              <div className="space-y-[1px]">
                {allDiagnostics.map((d, idx) => (
                  <button
                    key={`${d.targetId ?? d.file ?? "global"}-${idx}`}
                    type="button"
                    onClick={() => selectDiagnosticTarget(d.targetId, d.file, d.line)}
                    className="flex w-full items-start justify-between gap-2 rounded-[2px] px-2 py-1 text-left hover:bg-white/[0.05]"
                  >
                    <div className="flex min-w-0 items-start gap-2">
                      {d.severity === "error" ? (
                        <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#ff596c]" />
                      ) : d.severity === "warning" ? (
                        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#ffb84d]" />
                      ) : (
                        <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#70b2ff]" />
                      )}
                      <span className="break-words text-[var(--bl-text)]">
                        {d.message}
                      </span>
                    </div>
                    {d.file && (
                      <span className="inline-flex shrink-0 items-center gap-1 rounded-[2px] border border-[var(--bl-input-border)] bg-[var(--bl-panel-bg)] px-1.5 py-[1px] font-mono text-[10px] text-[#70b2ff]">
                        {d.file.split(/[\\/]/).pop()}
                        {d.line ? `:${d.line}` : ""}
                        <ExternalLink className="h-2.5 w-2.5" />
                      </span>
                    )}
                  </button>
                ))}
              </div>
            )
          ) : bottomTab === "build" ? (
            buildLines.length === 0 ? (
              <div className="px-2 py-2 font-mono text-[var(--bl-text-dim)]">
                Ready — press Ctrl+B or click Build to run colcon build --symlink-install.
              </div>
            ) : (
              <div className="space-y-[1px] px-1.5 font-mono text-[11px]">
                {buildLines.map((entry) => (
                  <AnsiLine key={entry.id} entry={entry} />
                ))}
              </div>
            )
          ) : bottomTab === "run" ? (
            !activeRun ? (
              <div className="px-2 py-2 font-mono text-[var(--bl-text-dim)]">
                No active run session — press F5 or right-click a node to run.
              </div>
            ) : filteredRunLines.length === 0 ? (
              <div className="px-2 py-2 font-mono text-[var(--bl-text-dim)]">
                Waiting for ROS 2 process stdout/stderr…
              </div>
            ) : (
              <div className="space-y-[1px] px-1.5 font-mono text-[11px]">
                {filteredRunLines.map((entry) => (
                  <AnsiLine key={entry.id} entry={entry} />
                ))}
              </div>
            )
          ) : outputLog.length === 0 ? (
            <div className="px-2 py-2 font-mono text-[var(--bl-text-dim)]">
              No info log entries.
            </div>
          ) : (
            <div className="space-y-[1px] font-mono text-[11px]">
              {outputLog.map((entry) => (
                <div key={entry.id} className="flex gap-2 px-1.5 py-[1px]">
                  <span className="shrink-0 text-[var(--bl-text-dim)]">
                    [{entry.ts}]
                  </span>
                  <span
                    className={
                      entry.level === "error"
                        ? "text-[#ff596c]"
                        : entry.level === "warn"
                          ? "text-[#ffb84d]"
                          : "text-[var(--bl-text)]"
                    }
                  >
                    {entry.text}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
