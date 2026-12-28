import { useLiveStore } from "../store/useLiveStore";

const INTERVALS = [1000, 2000, 5000, 10000];

/** F6.2/F6.3/F6.7: Design|Live tab switch, internals filter, poll interval, last poll and CLI errors. */
export function LiveStatusBar() {
  const view = useLiveStore((s) => s.view);
  const setView = useLiveStore((s) => s.setView);
  const hideInternals = useLiveStore((s) => s.hideInternals);
  const setHideInternals = useLiveStore((s) => s.setHideInternals);
  const intervalMs = useLiveStore((s) => s.intervalMs);
  const setIntervalMs = useLiveStore((s) => s.setIntervalMs);
  const graph = useLiveStore((s) => s.graph);
  const lastError = useLiveStore((s) => s.lastError);

  const tab = (v: "design" | "live", label: string) => (
    <button
      type="button"
      onClick={() => setView(v)}
      aria-pressed={view === v}
      className={`h-[20px] px-2 ${view === v ? "bg-[var(--bl-accent)] text-white" : "text-[var(--bl-text)] hover:bg-[var(--bl-btn-hover)]"}`}
    >
      {label}
    </button>
  );

  return (
    <div className="bl-menu absolute right-3 top-2 z-20 flex max-w-[70%] items-center gap-2 px-2 py-1 font-mono text-[10.5px] text-[var(--bl-text-muted)]">
      <div className="inline-flex overflow-hidden rounded-[3px] border border-[var(--bl-btn-border)]">
        {tab("design", "Overlay")}
        {tab("live", "Live only")}
      </div>
      <label className="inline-flex items-center gap-1" title="Hide /rosout, /parameter_events, _action/* and parameter services">
        <input
          type="checkbox"
          checked={hideInternals}
          onChange={(e) => setHideInternals(e.target.checked)}
        />
        hide internals
      </label>
      <select
        className="bl-input !h-[20px] !w-auto"
        value={intervalMs}
        onChange={(e) => setIntervalMs(Number(e.target.value))}
        aria-label="Poll interval"
      >
        {INTERVALS.map((ms) => (
          <option key={ms} value={ms}>
            {ms / 1000}s
          </option>
        ))}
      </select>
      <span className="truncate" title={graph?.errors.join("\n") || undefined}>
        {graph
          ? `${graph.nodes.length} nodes · ${graph.polledAtMs ? new Date(graph.polledAtMs).toLocaleTimeString() : "?"} · ${graph.durationMs}ms`
          : "polling…"}
      </span>
      {lastError && (
        <span className="max-w-64 truncate text-[#e5484d]" title={graph?.errors.join("\n") || lastError}>
          {lastError}
        </span>
      )}
    </div>
  );
}
