import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const pollLiveGraph = vi.fn();
vi.mock("../bindings", () => ({ commands: { pollLiveGraph: (...a: unknown[]) => pollLiveGraph(...a) } }));

import { useLiveStore } from "./useLiveStore";

const graph = { nodes: [], channels: [], polledAtMs: 1, durationMs: 3, errors: ["ros2 action list -t: timed out"] };

describe("useLiveStore (F6.1/F6.7)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    pollLiveGraph.mockReset().mockResolvedValue(graph);
  });
  afterEach(() => {
    useLiveStore.getState().setEnabled(false);
    vi.useRealTimers();
  });

  it("polls immediately and then on the interval, surfacing CLI errors", async () => {
    useLiveStore.getState().setEnabled(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(pollLiveGraph).toHaveBeenCalledTimes(1);
    expect(useLiveStore.getState().graph).toEqual(graph);
    expect(useLiveStore.getState().lastError).toContain("timed out");

    await vi.advanceTimersByTimeAsync(2000);
    expect(pollLiveGraph).toHaveBeenCalledTimes(2);

    useLiveStore.getState().setEnabled(false);
    await vi.advanceTimersByTimeAsync(10000);
    expect(pollLiveGraph).toHaveBeenCalledTimes(2);
    expect(useLiveStore.getState().graph).toBeNull();
  });

  it("does not stack polls while one is in flight", async () => {
    pollLiveGraph.mockReturnValue(new Promise(() => {}));
    useLiveStore.getState().setEnabled(true);
    await vi.advanceTimersByTimeAsync(6000);
    expect(pollLiveGraph).toHaveBeenCalledTimes(1);
    useLiveStore.setState({ polling: false });
  });
});
