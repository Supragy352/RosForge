import { create } from "zustand";
import { commands, type LiveGraph } from "../bindings";

export type LiveView = "design" | "live";

interface LiveState {
  enabled: boolean;
  view: LiveView;
  hideInternals: boolean;
  intervalMs: number;
  graph: LiveGraph | null;
  polling: boolean;
  lastError: string | null;
  setEnabled: (enabled: boolean) => void;
  setView: (view: LiveView) => void;
  setHideInternals: (hide: boolean) => void;
  setIntervalMs: (ms: number) => void;
  pollOnce: () => Promise<void>;
}

let timer: ReturnType<typeof setInterval> | null = null;

function restartTimer(get: () => LiveState) {
  if (timer) clearInterval(timer);
  timer = null;
  if (!get().enabled) return;
  timer = setInterval(() => void get().pollOnce(), get().intervalMs);
}

/** F6.1: Live toggle, polling the ROS graph every `intervalMs` (default 2s). */
export const useLiveStore = create<LiveState>()((set, get) => ({
  enabled: false,
  view: "design",
  hideInternals: true,
  intervalMs: 2000,
  graph: null,
  polling: false,
  lastError: null,

  setEnabled: (enabled) => {
    set(enabled ? { enabled } : { enabled, graph: null, view: "design", lastError: null });
    restartTimer(get);
    if (enabled) void get().pollOnce();
  },
  setView: (view) => set({ view }),
  setHideInternals: (hideInternals) => set({ hideInternals }),
  setIntervalMs: (intervalMs) => {
    set({ intervalMs });
    restartTimer(get);
  },

  pollOnce: async () => {
    // A slow poll (many nodes) must not pile up behind the interval.
    if (get().polling) return;
    set({ polling: true });
    try {
      const graph = await commands.pollLiveGraph();
      if (get().enabled) set({ graph, lastError: graph.errors[0] ?? null });
    } catch (err) {
      set({ lastError: String(err) });
    } finally {
      set({ polling: false });
    }
  },
}));
