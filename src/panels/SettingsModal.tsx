import { useEffect, useState, type FormEvent } from "react";
import { FolderSearch, RotateCcw, Save, X } from "lucide-react";
import {
  DEFAULT_SETTINGS,
  useAppStore,
  type ResolvedSettings,
} from "../store/useAppStore";
import { pickFolderDialog } from "../utils/dialog";

export function SettingsModal() {
  const open = useAppStore((s) => s.settingsOpen);
  const settings = useAppStore((s) => s.settings);
  const saving = useAppStore((s) => s.savingSettings);
  const errorMessage = useAppStore((s) => s.errorMessage);
  const saveSettings = useAppStore((s) => s.saveSettings);
  const setSettingsOpen = useAppStore((s) => s.setSettingsOpen);
  const clearError = useAppStore((s) => s.clearError);

  const [draft, setDraft] = useState<ResolvedSettings>(settings);

  useEffect(() => {
    if (open) {
      setDraft(settings);
      clearError();
    }
  }, [open, settings, clearError]);

  if (!open) return null;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const ok = await saveSettings(draft);
    if (ok) {
      setSettingsOpen(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-modal-title"
        className="bl-menu w-full max-w-xl overflow-hidden"
      >
        <div className="bl-area-header flex items-center justify-between px-3.5">
          <div className="flex items-center gap-2">
            <h2
              id="settings-modal-title"
              className="text-[12px] font-semibold text-[var(--bl-text-hi)]"
            >
              Preferences
            </h2>
            <span className="font-mono text-[10px] text-[var(--bl-text-dim)]">
              ~/.config/rosforge/settings.json
            </span>
          </div>
          <button
            type="button"
            onClick={() => setSettingsOpen(false)}
            className="bl-btn !h-[20px] !px-1.5"
            aria-label="Close settings"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        <form
          onSubmit={(e) => void handleSubmit(e)}
          className="space-y-3 bg-[var(--bl-panel-bg)] p-4"
        >
          {errorMessage && (
            <div className="rounded-[3px] border border-[#9e3340] bg-[#4a1c23] px-3 py-1.5 text-[11px] text-[#ff9aa3]">
              {errorMessage}
            </div>
          )}

          <div className="bl-subpanel space-y-2.5 p-2.5">
            <div className="text-[10.5px] font-semibold text-[var(--bl-text-hi)]">
              ROS 2 Environment
            </div>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
              <div className="sm:col-span-2">
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  ROS 2 Setup Script Path
                </label>
                <input
                  type="text"
                  value={draft.rosSetupPath}
                  onChange={(e) =>
                    setDraft({ ...draft, rosSetupPath: e.target.value })
                  }
                  placeholder="/opt/ros/jazzy/setup.bash"
                  className="bl-input font-mono"
                />
              </div>

              <div>
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  WSL Distro (Windows)
                </label>
                <input
                  type="text"
                  value={draft.wslDistro ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      wslDistro: e.target.value.trim() ? e.target.value : null,
                    })
                  }
                  placeholder="RosForge-Ubuntu-24.04"
                  className="bl-input font-mono"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
              <div className="sm:col-span-2">
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  Default Workspace Path
                </label>
                <div className="flex items-center gap-1.5">
                  <input
                    type="text"
                    value={draft.defaultWorkspace ?? ""}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        defaultWorkspace: e.target.value.trim()
                          ? e.target.value
                          : null,
                      })
                    }
                    placeholder="~/ros2_ws"
                    className="bl-input min-w-0 flex-1 font-mono"
                  />
                  <button
                    type="button"
                    onClick={async () => {
                      try {
                        const picked = await pickFolderDialog(
                          "Select Default ROS 2 Workspace",
                          draft.defaultWorkspace ?? undefined
                        );
                        if (picked) {
                          setDraft({ ...draft, defaultWorkspace: picked });
                        }
                      } catch {
                        // Fallback to manual entry
                      }
                    }}
                    title="Browse for default workspace folder"
                    className="bl-btn shrink-0"
                  >
                    <FolderSearch className="h-3 w-3 text-[#ed9e5c]" />
                    Browse
                  </button>
                </div>
              </div>

              <div>
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  ROS_DOMAIN_ID
                </label>
                <input
                  type="number"
                  min={0}
                  max={232}
                  value={draft.rosDomainId}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      rosDomainId: Number.parseInt(e.target.value || "0", 10),
                    })
                  }
                  className="bl-input font-mono"
                />
              </div>
            </div>
          </div>

          <div className="bl-subpanel space-y-2.5 p-2.5">
            <div className="text-[10.5px] font-semibold text-[var(--bl-text-hi)]">
              Authoring & Build Pipeline
            </div>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <div>
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  Default Maintainer Name
                </label>
                <input
                  type="text"
                  value={draft.defaultMaintainerName}
                  onChange={(e) =>
                    setDraft({ ...draft, defaultMaintainerName: e.target.value })
                  }
                  placeholder="Jane Doe"
                  className="bl-input"
                />
              </div>

              <div>
                <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                  Default Maintainer Email
                </label>
                <input
                  type="email"
                  value={draft.defaultMaintainerEmail}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      defaultMaintainerEmail: e.target.value,
                    })
                  }
                  placeholder="jane@example.com"
                  className="bl-input"
                />
              </div>
            </div>

            <div>
              <label className="mb-0.5 block text-[10.5px] text-[var(--bl-text-muted)]">
                External Editor Command (<code className="font-mono">{"{file}"}</code>,{" "}
                <code className="font-mono">{"{line}"}</code>)
              </label>
              <input
                type="text"
                value={draft.externalEditorCommand}
                onChange={(e) =>
                  setDraft({ ...draft, externalEditorCommand: e.target.value })
                }
                placeholder="code -g {file}:{line}"
                className="bl-input font-mono"
              />
            </div>

            <label className="flex items-center justify-between rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2.5 py-1.5">
              <div>
                <div className="text-[11px] font-medium text-[var(--bl-text)]">
                  Build before running
                </div>
                <div className="text-[10px] text-[var(--bl-text-dim)]">
                  Automatically run colcon build before launching nodes
                </div>
              </div>
              <input
                type="checkbox"
                checked={draft.buildBeforeRun}
                onChange={(e) =>
                  setDraft({ ...draft, buildBeforeRun: e.target.checked })
                }
                className="h-3.5 w-3.5 accent-[#4772b3]"
              />
            </label>
          </div>

          <div className="flex items-center justify-between border-t border-[var(--bl-input-border)] pt-3">
            <button
              type="button"
              onClick={() =>
                setDraft({
                  ...DEFAULT_SETTINGS,
                  theme: draft.theme,
                  recentWorkspaces: draft.recentWorkspaces,
                })
              }
              className="bl-btn !h-[24px]"
            >
              <RotateCcw className="h-3 w-3" />
              Reset Defaults
            </button>

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => setSettingsOpen(false)}
                className="bl-btn !h-[24px] !px-3"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={saving}
                className="bl-btn-primary !h-[24px] !px-3.5"
              >
                <Save className="h-3.5 w-3.5" />
                {saving ? "Saving…" : "Save Preferences"}
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
}
