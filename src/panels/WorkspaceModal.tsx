import { useEffect, useState, type FormEvent } from "react";
import { Clock, FileCode2, FolderOpen, FolderSearch, X } from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import { useProjectStore } from "../store/useProjectStore";
import { pickFolderDialog } from "../utils/dialog";

export function WorkspaceModal() {
  const open = useProjectStore((s) => s.workspaceModalOpen);
  const setOpen = useProjectStore((s) => s.setWorkspaceModalOpen);
  const openWorkspace = useProjectStore((s) => s.openWorkspace);
  const createExampleWorkspace = useProjectStore((s) => s.createExampleWorkspace);
  const appendLog = useProjectStore((s) => s.appendLog);
  const settings = useAppStore((s) => s.settings);

  const [wsPath, setWsPath] = useState("");
  const [projName, setProjName] = useState("");
  const [busy, setBusy] = useState(false);
  const [picking, setPicking] = useState(false);
  const [pickerError, setPickerError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setWsPath(
        settings.defaultWorkspace ||
          settings.recentWorkspaces[0] ||
          "~/rosforge_ws"
      );
      setProjName("");
      setPickerError(null);
    }
  }, [open, settings.defaultWorkspace, settings.recentWorkspaces]);

  if (!open) return null;

  const handleBrowse = async () => {
    setPicking(true);
    setPickerError(null);
    try {
      const selected = await pickFolderDialog(
        "Select ROS 2 Workspace Folder",
        wsPath
      );
      if (selected) {
        setWsPath(selected);
      }
    } catch (err) {
      const msg = `Native folder picker unavailable (${String(err)}). You can still type a path directly.`;
      setPickerError(msg);
      appendLog("warn", msg);
    } finally {
      setPicking(false);
    }
  };

  const handleOpen = async (e: FormEvent) => {
    e.preventDefault();
    if (!wsPath.trim()) return;
    setBusy(true);
    await openWorkspace(wsPath, projName || undefined);
    setBusy(false);
  };

  const handleExample = async () => {
    if (!wsPath.trim()) return;
    setBusy(true);
    await createExampleWorkspace(wsPath);
    setBusy(false);
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4">
      <div
        role="dialog"
        aria-modal="true"
        className="bl-menu w-full max-w-lg overflow-hidden"
      >
        <div className="bl-area-header flex items-center justify-between px-3.5">
          <span className="text-[12px] font-semibold text-[var(--bl-text-hi)]">
            Open / Initialize ROS 2 Workspace
          </span>
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="bl-btn !h-[20px] !px-1.5"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        <form
          onSubmit={(e) => void handleOpen(e)}
          className="space-y-3 bg-[var(--bl-panel-bg)] p-4"
        >
          <div>
            <label className="mb-1 block text-[11px] text-[var(--bl-text-muted)]">
              Workspace Directory (<code className="font-mono">~</code>{" "}
              supported; creates <code className="font-mono">src/</code> and{" "}
              <code className="font-mono">.rosforge.json</code>)
            </label>
            <div className="flex items-center gap-1.5">
              <input
                autoFocus
                type="text"
                required
                value={wsPath}
                onChange={(e) => setWsPath(e.target.value)}
                placeholder="~/ros2_ws"
                className="bl-input min-w-0 flex-1 font-mono"
              />
              <button
                type="button"
                disabled={busy || picking}
                onClick={() => void handleBrowse()}
                title="Browse for workspace folder"
                className="bl-btn shrink-0"
              >
                <FolderSearch className="h-3.5 w-3.5 text-[#ed9e5c]" />
                {picking ? "Picking…" : "Browse…"}
              </button>
            </div>
            {pickerError && (
              <p className="mt-1 text-[10.5px] text-[#ffb84d]">{pickerError}</p>
            )}
          </div>

          <div>
            <label className="mb-1 block text-[11px] text-[var(--bl-text-muted)]">
              Project Name (optional, for new workspaces)
            </label>
            <input
              type="text"
              value={projName}
              onChange={(e) => setProjName(e.target.value)}
              placeholder="Derived from directory name"
              className="bl-input"
            />
          </div>

          {settings.recentWorkspaces.length > 0 && (
            <div>
              <div className="mb-1 flex items-center gap-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                <Clock className="h-3 w-3" />
                Recent Workspaces
              </div>
              <div className="max-h-32 space-y-[1px] overflow-y-auto rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] p-1">
                {settings.recentWorkspaces.map((recent) => (
                  <button
                    key={recent}
                    type="button"
                    onClick={() => void openWorkspace(recent)}
                    className="bl-menu-item font-mono text-[11px]"
                  >
                    <span className="truncate">{recent}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--bl-input-border)] pt-3">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleExample()}
              className="bl-btn !h-[24px]"
            >
              <FileCode2 className="h-3.5 w-3.5 text-[#63c763]" />
              Init Talker/Listener Demo
            </button>

            <div className="flex gap-1.5">
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="bl-btn !h-[24px] !px-3"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={busy}
                className="bl-btn-primary !h-[24px] !px-3.5"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                {busy ? "Opening…" : "Open Workspace"}
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
}
