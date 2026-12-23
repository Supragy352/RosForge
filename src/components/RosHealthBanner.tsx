import { AlertTriangle, RefreshCw, Settings as SettingsIcon } from "lucide-react";
import { useAppStore } from "../store/useAppStore";

export function RosHealthBanner() {
  const rosHealth = useAppStore((s) => s.rosHealth);
  const checkingHealth = useAppStore((s) => s.checkingHealth);
  const refreshRosHealth = useAppStore((s) => s.refreshRosHealth);
  const setSettingsOpen = useAppStore((s) => s.setSettingsOpen);

  if (!rosHealth || rosHealth.available) {
    return null;
  }

  return (
    <div
      role="alert"
      className="flex flex-wrap items-center justify-between gap-2 rounded-[3px] border border-[#9e6514] bg-[#3d280a] px-3 py-1.5 text-[11px] text-[#ffe1ad]"
    >
      <div className="flex min-w-0 items-center gap-2">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[#ffa028]" />
        <div className="min-w-0 truncate">
          <span className="font-medium">
            ROS 2 environment not detected — {rosHealth.message}
          </span>{" "}
          <code className="rounded-[2px] bg-black/30 px-1 py-[1px] font-mono text-[10px]">
            {rosHealth.rosSetupPath}
          </code>
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          onClick={() => void refreshRosHealth()}
          disabled={checkingHealth}
          className="bl-btn !h-[20px]"
        >
          <RefreshCw
            className={`h-3 w-3 ${checkingHealth ? "animate-spin" : ""}`}
          />
          Retry
        </button>
        <button
          type="button"
          onClick={() => setSettingsOpen(true)}
          className="bl-btn-primary !h-[20px]"
        >
          <SettingsIcon className="h-3 w-3" />
          Configure Path
        </button>
      </div>
    </div>
  );
}
