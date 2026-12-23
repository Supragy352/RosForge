import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  FileCode2,
  FileDiff,
  FilePlus2,
  X,
} from "lucide-react";
import type { FileChangeStatus, FileResolution } from "../bindings";
import { useProjectStore } from "../store/useProjectStore";

const STATUS_META: Record<
  FileChangeStatus,
  { label: string; color: string }
> = {
  created: { label: "NEW", color: "#78f244" },
  modified: { label: "MOD", color: "#70b2ff" },
  unchanged: { label: "SYNC", color: "#808080" },
  modified_outside_regions: { label: "HAND-EDITED", color: "#ffa028" },
};

export function GeneratePreviewModal() {
  const open = useProjectStore((s) => s.generateModalOpen);
  const preview = useProjectStore((s) => s.generatePreview);
  const generating = useProjectStore((s) => s.generating);
  const setOpen = useProjectStore((s) => s.setGenerateModalOpen);
  const applyGenerate = useProjectStore((s) => s.applyGenerate);

  const [selectedPath, setSelectedPath] = useState<string>("");
  const [viewMode, setViewMode] = useState<"diff" | "full">("diff");
  const [resolutions, setResolutions] = useState<Record<string, FileResolution>>(
    {}
  );

  useEffect(() => {
    if (!open || !preview) return;
    const firstInteresting =
      preview.files.find((f) => f.status === "modified_outside_regions") ??
      preview.files.find((f) => f.status !== "unchanged") ??
      preview.files[0];
    setSelectedPath(firstInteresting?.relPath ?? "");

    const initial: Record<string, FileResolution> = {};
    for (const f of preview.files) {
      initial[f.relPath] =
        f.status === "modified_outside_regions" ? "skip" : "overwrite";
    }
    setResolutions(initial);
  }, [open, preview]);

  const activeFile = useMemo(
    () =>
      preview?.files.find((f) => f.relPath === selectedPath) ??
      preview?.files[0],
    [preview, selectedPath]
  );

  if (!open || !preview) return null;

  const handEditedCount = preview.files.filter(
    (f) => f.status === "modified_outside_regions"
  ).length;
  const changedCount = preview.files.filter(
    (f) => f.status !== "unchanged"
  ).length;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4">
      <div
        role="dialog"
        aria-modal="true"
        className="bl-menu flex h-[82vh] w-full max-w-5xl flex-col overflow-hidden"
      >
        <div className="bl-area-header flex shrink-0 items-center justify-between px-3.5">
          <div className="flex items-center gap-2.5">
            <FileCode2 className="h-3.5 w-3.5 text-[#70b2ff]" />
            <span className="text-[12px] font-semibold text-[var(--bl-text-hi)]">
              Generate Packages Preview
            </span>
            <span className="font-mono text-[10.5px] text-[var(--bl-text-muted)]">
              {preview.files.length} files · {changedCount} changed
              {handEditedCount > 0
                ? ` · ${handEditedCount} modified outside regions`
                : ""}
            </span>
          </div>
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="bl-btn !h-[20px] !px-1.5"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        {preview.hasErrors && (
          <div className="flex items-center gap-2 border-b border-[#9e3340] bg-[#4a1c23] px-4 py-2 text-[11px] text-[#ff9aa3]">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            Generation is blocked while validation errors exist. Fix errors in the
            Problems panel first.
          </div>
        )}

        <div className="flex min-h-0 flex-1">
          {/* Left File Tree */}
          <div className="w-72 shrink-0 overflow-y-auto border-r border-[var(--bl-border-hard)] bg-[var(--bl-input-bg)] p-1.5">
            <div className="space-y-[2px]">
              {preview.files.map((f) => {
                const meta = STATUS_META[f.status];
                const isSelected = activeFile?.relPath === f.relPath;
                return (
                  <button
                    key={f.relPath}
                    type="button"
                    onClick={() => setSelectedPath(f.relPath)}
                    className={`flex w-full flex-col gap-0.5 rounded-[3px] px-2 py-1.5 text-left text-[11px] ${
                      isSelected
                        ? "bg-[var(--bl-accent)] text-white"
                        : "text-[var(--bl-text)] hover:bg-white/[0.05]"
                    }`}
                  >
                    <div className="flex items-center gap-1.5">
                      {f.status === "created" ? (
                        <FilePlus2 className="h-3 w-3 shrink-0 text-[#78f244]" />
                      ) : f.status === "modified_outside_regions" ? (
                        <AlertTriangle className="h-3 w-3 shrink-0 text-[#ffa028]" />
                      ) : f.status === "modified" ? (
                        <FileDiff className="h-3 w-3 shrink-0 text-[#70b2ff]" />
                      ) : (
                        <FileCode2 className="h-3 w-3 shrink-0 opacity-65" />
                      )}
                      <span className="truncate font-mono text-[10.5px]">
                        {f.relPath}
                      </span>
                    </div>
                    <div className="flex items-center justify-between pl-4 font-mono text-[9px]">
                      <span style={{ color: isSelected ? "#ffffff" : meta.color }}>
                        {meta.label}
                      </span>
                      {f.status === "modified_outside_regions" && (
                        <span className="opacity-85">
                          [{resolutions[f.relPath] ?? "skip"}]
                        </span>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          </div>

          {/* Right Diff / Source View */}
          <div className="flex min-w-0 flex-1 flex-col">
            {activeFile ? (
              <>
                <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--bl-border-hard)] bg-[var(--bl-panel-bg)] px-3 py-1.5">
                  <span className="truncate font-mono text-[11px] font-medium text-[var(--bl-text-hi)]">
                    {activeFile.relPath}
                  </span>

                  <div className="flex items-center gap-2">
                    {activeFile.status === "modified_outside_regions" && (
                      <div className="flex items-center gap-1.5 rounded-[3px] border border-[#9e6514] bg-[#4a300b] px-2 py-0.5 text-[10.5px]">
                        <span className="text-[#ffd48a]">Action:</span>
                        <select
                          value={resolutions[activeFile.relPath] ?? "skip"}
                          onChange={(e) =>
                            setResolutions((prev) => ({
                              ...prev,
                              [activeFile.relPath]: e.target
                                .value as FileResolution,
                            }))
                          }
                          className="bl-input !h-[20px] !w-auto !py-0 !text-[10.5px]"
                        >
                          <option value="skip">Skip this file</option>
                          <option value="overwrite">Overwrite (keep regions)</option>
                          {activeFile.nodeId && (
                            <option value="convert_to_handwritten">
                              Convert node to handwritten
                            </option>
                          )}
                        </select>
                      </div>
                    )}

                    <div className="inline-flex">
                      <button
                        type="button"
                        onClick={() => setViewMode("diff")}
                        className={`h-[20px] rounded-l-[3px] border border-[var(--bl-btn-border)] px-2 text-[10.5px] ${
                          viewMode === "diff"
                            ? "bg-[var(--bl-accent)] text-white"
                            : "bg-[var(--bl-btn-bg)] text-[var(--bl-text-muted)]"
                        }`}
                      >
                        Diff
                      </button>
                      <button
                        type="button"
                        onClick={() => setViewMode("full")}
                        className={`h-[20px] rounded-r-[3px] border border-l-0 border-[var(--bl-btn-border)] px-2 text-[10.5px] ${
                          viewMode === "full"
                            ? "bg-[var(--bl-accent)] text-white"
                            : "bg-[var(--bl-btn-bg)] text-[var(--bl-text-muted)]"
                        }`}
                      >
                        Full File
                      </button>
                    </div>
                  </div>
                </div>

                <pre
                  style={{ backgroundColor: "var(--bl-console-bg)" }}
                  className="min-h-0 flex-1 overflow-auto p-3.5 font-mono text-[11px] leading-[1.5] text-[var(--bl-text)]"
                >
                  {viewMode === "diff" && activeFile.unifiedDiff
                    ? activeFile.unifiedDiff.split("\n").map((line, idx) => {
                        const cls =
                          line.startsWith("+") && !line.startsWith("+++")
                            ? "bg-[#1f3d23] text-[#a6f3a6]"
                            : line.startsWith("-") && !line.startsWith("---")
                              ? "bg-[#451d24] text-[#ffadb6]"
                              : line.startsWith("@@")
                                ? "text-[#70b2ff]"
                                : "text-[var(--bl-text)]";
                        return (
                          <div key={idx} className={`px-1 ${cls}`}>
                            {line || " "}
                          </div>
                        );
                      })
                    : activeFile.content || "(empty file)"}
                </pre>
              </>
            ) : (
              <div className="flex flex-1 items-center justify-center text-[11px] text-[var(--bl-text-dim)]">
                No files to generate. Add a package first.
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-[var(--bl-border-hard)] bg-[var(--bl-header-bg)] px-4 py-2">
          <div className="flex items-center gap-1.5 text-[11px] text-[var(--bl-text-muted)]">
            <CheckCircle2 className="h-3.5 w-3.5 text-[#78f244]" />
            Protected <code className="font-mono">rosforge:user</code> regions are
            preserved across regenerations.
          </div>
          <div className="flex gap-1.5">
            <button
              type="button"
              onClick={() => setOpen(false)}
              className="bl-btn !h-[24px] !px-3"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={
                generating || preview.hasErrors || preview.files.length === 0
              }
              onClick={() => void applyGenerate(resolutions)}
              className="bl-btn-primary !h-[24px] !px-3.5"
            >
              <FileCode2 className="h-3.5 w-3.5" />
              {generating ? "Generating…" : "Generate Files"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
