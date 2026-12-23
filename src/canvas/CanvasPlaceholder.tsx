import { useState } from "react";
import {
  Activity,
  CheckCircle2,
  Cpu,
  RefreshCw,
  Settings as SettingsIcon,
  Terminal,
  XCircle,
} from "lucide-react";
import { useAppStore } from "../store/useAppStore";

export function CanvasPlaceholder() {
  const settings = useAppStore((s) => s.settings);
  const rosHealth = useAppStore((s) => s.rosHealth);
  const pingResult = useAppStore((s) => s.pingResult);
  const pinging = useAppStore((s) => s.pinging);
  const checkingHealth = useAppStore((s) => s.checkingHealth);
  const runPing = useAppStore((s) => s.runPing);
  const refreshRosHealth = useAppStore((s) => s.refreshRosHealth);
  const setSettingsOpen = useAppStore((s) => s.setSettingsOpen);

  const [pingInput, setPingInput] = useState("hello rosforge");

  return (
    <div
      style={{ backgroundColor: "var(--bl-canvas-bg)" }}
      className="relative flex flex-1 flex-col overflow-auto p-6"
    >
      <div className="mx-auto flex w-full max-w-4xl flex-1 flex-col justify-center gap-4">
        <div className="space-y-1">
          <div className="font-mono text-[10.5px] uppercase tracking-wider text-[var(--bl-text-dim)]">
            RosForge Diagnostics Shell
          </div>
          <h1 className="text-[16px] font-semibold text-[var(--bl-text-hi)]">
            Workspace Environment & IPC Status
          </h1>
        </div>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <section className="bl-subpanel flex flex-col justify-between p-3">
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--bl-text)]">
                  <Cpu className="h-3.5 w-3.5 text-[#70b2ff]" />
                  Backend IPC
                </span>
                {pingResult?.ok ? (
                  <CheckCircle2 className="h-3.5 w-3.5 text-[#78f244]" />
                ) : (
                  <XCircle className="h-3.5 w-3.5 text-[var(--bl-text-dim)]" />
                )}
              </div>

              <div className="rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2.5 py-1.5 font-mono text-[11px]">
                {pingResult ? (
                  <div className="space-y-0.5">
                    <div>reply: {pingResult.reply}</div>
                    <div className="text-[var(--bl-text-dim)]">
                      v{pingResult.appVersion} · {pingResult.platform}
                    </div>
                  </div>
                ) : (
                  <span className="text-[var(--bl-text-dim)]">No response yet</span>
                )}
              </div>
            </div>

            <div className="mt-3 flex gap-1.5">
              <input
                type="text"
                value={pingInput}
                onChange={(e) => setPingInput(e.target.value)}
                placeholder="Ping message"
                className="bl-input min-w-0 flex-1"
              />
              <button
                type="button"
                onClick={() => void runPing(pingInput)}
                disabled={pinging}
                className="bl-btn-primary shrink-0"
              >
                <Activity className="h-3 w-3" />
                Ping
              </button>
            </div>
          </section>

          <section className="bl-subpanel flex flex-col justify-between p-3">
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--bl-text)]">
                  <Terminal className="h-3.5 w-3.5 text-[#63c763]" />
                  ROS 2 Environment
                </span>
                {rosHealth?.available ? (
                  <CheckCircle2 className="h-3.5 w-3.5 text-[#78f244]" />
                ) : (
                  <XCircle className="h-3.5 w-3.5 text-[#ffa028]" />
                )}
              </div>

              <div className="space-y-1 text-[11px]">
                <div>{rosHealth ? rosHealth.message : "Checking ROS 2…"}</div>
                <div className="truncate font-mono text-[10px] text-[var(--bl-text-dim)]">
                  {settings.rosSetupPath}
                </div>
                <div className="font-mono text-[10px] text-[var(--bl-text-dim)]">
                  DOMAIN_ID={settings.rosDomainId}
                  {rosHealth?.rosDistro ? ` · ${rosHealth.rosDistro}` : ""}
                </div>
              </div>
            </div>

            <div className="mt-3">
              <button
                type="button"
                onClick={() => void refreshRosHealth()}
                disabled={checkingHealth}
                className="bl-btn w-full"
              >
                <RefreshCw
                  className={`h-3 w-3 ${checkingHealth ? "animate-spin" : ""}`}
                />
                Re-check ros2 --help
              </button>
            </div>
          </section>

          <section className="bl-subpanel flex flex-col justify-between p-3">
            <div className="space-y-2">
              <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--bl-text)]">
                <SettingsIcon className="h-3.5 w-3.5 text-[#ed9e5c]" />
                Preferences Store
              </span>

              <dl className="space-y-1 text-[11px]">
                <div className="flex justify-between gap-2">
                  <dt className="text-[var(--bl-text-dim)]">Editor:</dt>
                  <dd className="truncate font-mono">
                    {settings.externalEditorCommand}
                  </dd>
                </div>
                <div className="flex justify-between gap-2">
                  <dt className="text-[var(--bl-text-dim)]">Workspace:</dt>
                  <dd className="truncate font-mono">
                    {settings.defaultWorkspace ?? "(unset)"}
                  </dd>
                </div>
                <div className="flex justify-between gap-2">
                  <dt className="text-[var(--bl-text-dim)]">Maintainer:</dt>
                  <dd className="truncate">
                    {settings.defaultMaintainerName || "(unset)"}
                  </dd>
                </div>
              </dl>
            </div>

            <div className="mt-3">
              <button
                type="button"
                onClick={() => setSettingsOpen(true)}
                className="bl-btn w-full"
              >
                <SettingsIcon className="h-3 w-3" />
                Open Preferences
              </button>
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}
