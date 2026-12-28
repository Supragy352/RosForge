import { useCallback, useEffect, useRef, useState } from "react";
import {
  Bug,
  Check,
  ChevronDown,
  ClipboardCopy,
  Cpu,
  FileCode2,
  FolderOpen,
  Hammer,
  Import,
  Activity,
  LayoutGrid,
  Loader2,
  Moon,
  Network,
  Package as PackageIcon,
  Play,
  Redo2,
  RefreshCw,
  Save,
  Search,
  Settings as SettingsIcon,
  Square,
  Sun,
  Terminal,
  Trash2,
  Undo2,
} from "lucide-react";
import { commands } from "./bindings";
import { GraphCanvas } from "./canvas/GraphCanvas";
import { computeAutoLayout } from "./canvas/layout";
import { RosHealthBanner } from "./components/RosHealthBanner";
import { BottomPanel } from "./panels/BottomPanel";
import { GeneratePreviewModal } from "./panels/GeneratePreviewModal";
import { Inspector } from "./panels/Inspector";
import { Palette } from "./panels/Palette";
import { SettingsModal } from "./panels/SettingsModal";
import { WorkspaceModal } from "./panels/WorkspaceModal";
import { useAppStore } from "./store/useAppStore";
import { useProjectStore } from "./store/useProjectStore";
import { useRunnerStore } from "./store/useRunnerStore";
import { useLiveStore } from "./store/useLiveStore";

export default function App() {
  const settings = useAppStore((s) => s.settings);
  const rosHealth = useAppStore((s) => s.rosHealth);
  const liveEnabled = useLiveStore((s) => s.enabled);
  const setLiveEnabled = useLiveStore((s) => s.setEnabled);
  const pingResult = useAppStore((s) => s.pingResult);
  const statusMessage = useAppStore((s) => s.statusMessage);
  const errorMessage = useAppStore((s) => s.errorMessage);
  const bootstrapping = useAppStore((s) => s.bootstrapping);
  const bootstrap = useAppStore((s) => s.bootstrap);
  const toggleTheme = useAppStore((s) => s.toggleTheme);
  const setSettingsOpen = useAppStore((s) => s.setSettingsOpen);

  const project = useProjectStore((s) => s.project);
  const dirty = useProjectStore((s) => s.dirty);
  const saving = useProjectStore((s) => s.saving);
  const diagnostics = useProjectStore((s) => s.diagnostics);
  const saveNow = useProjectStore((s) => s.saveNow);
  const setPositions = useProjectStore((s) => s.setPositions);
  const setWorkspaceModalOpen = useProjectStore((s) => s.setWorkspaceModalOpen);
  const openGeneratePreview = useProjectStore((s) => s.openGeneratePreview);
  const syncWorkspaceNow = useProjectStore((s) => s.syncWorkspaceNow);
  const importPackages = useProjectStore((s) => s.importPackages);
  const syncing = useProjectStore((s) => s.syncing);
  const addPackage = useProjectStore((s) => s.addPackage);
  const addNode = useProjectStore((s) => s.addNode);
  const addChannel = useProjectStore((s) => s.addChannel);
  const loadCatalog = useProjectStore((s) => s.loadCatalog);
  const appendLog = useProjectStore((s) => s.appendLog);
  const setBottomTab = useProjectStore((s) => s.setBottomTab);

  const initRunnerListeners = useRunnerStore((s) => s.initListeners);
  const building = useRunnerStore((s) => s.building);
  const runs = useRunnerStore((s) => s.runs);
  const buildDiagnostics = useRunnerStore((s) => s.buildDiagnostics);
  const buildProject = useRunnerStore((s) => s.buildProject);
  const cancelBuild = useRunnerStore((s) => s.cancelBuild);
  const cleanWorkspace = useRunnerStore((s) => s.cleanWorkspace);
  const runWholeProject = useRunnerStore((s) => s.runWholeProject);
  const runPackageLaunch = useRunnerStore((s) => s.runPackageLaunch);
  const runSingleNode = useRunnerStore((s) => s.runSingleNode);

  const [searchOpen, setSearchOpen] = useState(false);
  const [layingOut, setLayingOut] = useState(false);
  const [inspectMenuOpen, setInspectMenuOpen] = useState(false);
  const [buildMenuOpen, setBuildMenuOpen] = useState(false);
  const [runMenuOpen, setRunMenuOpen] = useState(false);
  const [copiedSnapshot, setCopiedSnapshot] = useState(false);
  const inspectMenuRef = useRef<HTMLDivElement | null>(null);
  const buildMenuRef = useRef<HTMLDivElement | null>(null);
  const runMenuRef = useRef<HTMLDivElement | null>(null);

  const errorCount = diagnostics.filter((d) => d.severity === "error").length;
  const warningCount = diagnostics.filter((d) => d.severity === "warning").length;
  const buildErrorCount = buildDiagnostics.filter((d) => d.severity === "error").length;
  const activeRunCount = runs.filter((r) => r.status === "running").length;

  useEffect(() => {
    void bootstrap().then(() => {
      void loadCatalog(false);
    });
  }, [bootstrap, loadCatalog]);

  useEffect(() => {
    let cleanup: (() => void) | null = null;
    let disposed = false;
    void initRunnerListeners().then((fn) => {
      if (disposed) {
        fn();
      } else {
        cleanup = fn;
      }
    });
    return () => {
      disposed = true;
      cleanup?.();
    };
  }, [initRunnerListeners]);

  useEffect(() => {
    if (!inspectMenuOpen && !buildMenuOpen && !runMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (
        inspectMenuOpen &&
        inspectMenuRef.current &&
        !inspectMenuRef.current.contains(target)
      ) {
        setInspectMenuOpen(false);
      }
      if (
        buildMenuOpen &&
        buildMenuRef.current &&
        !buildMenuRef.current.contains(target)
      ) {
        setBuildMenuOpen(false);
      }
      if (
        runMenuOpen &&
        runMenuRef.current &&
        !runMenuRef.current.contains(target)
      ) {
        setRunMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [inspectMenuOpen, buildMenuOpen, runMenuOpen]);

  const handleOpenDevtools = useCallback(
    async (toggle = false) => {
      try {
        await commands.openDevtools(toggle);
      } catch (err) {
        appendLog("error", `Failed to open Web Inspector: ${String(err)}`);
      }
    },
    [appendLog]
  );

  const handleCopyDebugSnapshot = useCallback(async () => {
    const pState = useProjectStore.getState();
    const aState = useAppStore.getState();
    const domNodes = Array.from(
      document.querySelectorAll<HTMLElement>(".react-flow__node")
    ).map((el) => {
      const r = el.getBoundingClientRect();
      return {
        id: el.dataset.id ?? el.getAttribute("data-id"),
        classes: el.className,
        rect: {
          x: Math.round(r.x),
          y: Math.round(r.y),
          w: Math.round(r.width),
          h: Math.round(r.height),
        },
      };
    });

    const snapshot = {
      capturedAt: new Date().toISOString(),
      appVersion: aState.pingResult?.appVersion ?? "0.1.0",
      platform: aState.pingResult?.platform ?? navigator.platform,
      window: {
        width: window.innerWidth,
        height: window.innerHeight,
        devicePixelRatio: window.devicePixelRatio,
        theme: aState.settings.theme,
      },
      rosHealth: aState.rosHealth,
      project: pState.project
        ? {
            name: pState.project.name,
            workspacePath: pState.project.workspacePath,
            dirty: pState.dirty,
            counts: {
              packages: pState.project.packages.length,
              nodes: pState.project.packages.reduce(
                (acc, p) => acc + p.nodes.length,
                0
              ),
              channels: pState.project.channels.length,
            },
            positions: pState.project.canvas.positions,
          }
        : null,
      selected: pState.selected,
      domNodes,
      diagnostics: pState.diagnostics,
      recentLogs: pState.outputLog.slice(-15),
      runner: (({ building, activeBuildId, lastBuild, pendingRunAfterBuild, runs }) => ({
        building,
        activeBuildId,
        lastBuild,
        pendingRunAfterBuild,
        runs: runs.map(({ runId, label, command, status, exitCode }) => ({ runId, label, command, status, exitCode })),
      }))(useRunnerStore.getState()),
    };

    const text = JSON.stringify(snapshot, null, 2);
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
      } else {
        throw new Error("Clipboard API unavailable");
      }
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }

    setCopiedSnapshot(true);
    appendLog("info", "Copied RosForge debug snapshot JSON to clipboard.");
    window.setTimeout(() => setCopiedSnapshot(false), 1800);
  }, [appendLog]);

  const handleAutoLayout = useCallback(async () => {
    if (!project) return;
    setLayingOut(true);
    try {
      const positions = await computeAutoLayout(project);
      setPositions(positions);
      appendLog("info", "Applied ELK auto-layout to node tree.");
    } catch (err) {
      appendLog("error", `Auto-layout failed: ${String(err)}`);
    } finally {
      setLayingOut(false);
    }
  }, [project, setPositions, appendLog]);

  // F5.4: import, then auto-layout the freshly discovered graph.
  const handleImport = useCallback(async () => {
    if (!(await importPackages())) return;
    const latest = useProjectStore.getState().project;
    if (latest) setPositions(await computeAutoLayout(latest));
  }, [importPackages, setPositions]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === "F12" || (mod && e.shiftKey && key === "i")) {
        e.preventDefault();
        void handleOpenDevtools(true);
        return;
      }
      if (mod && key === "s") {
        e.preventDefault();
        void saveNow();
        return;
      }
      if (mod && key === "z") {
        const tag = (document.activeElement as HTMLElement | null)?.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA") return;
        e.preventDefault();
        if (e.shiftKey) {
          useProjectStore.temporal.getState().redo();
        } else {
          useProjectStore.temporal.getState().undo();
        }
        void useProjectStore.getState().runValidation();
        return;
      }
      if (mod && key === "g") {
        e.preventDefault();
        if (project && errorCount === 0) {
          void openGeneratePreview();
        }
        return;
      }
      if (mod && key === "b") {
        e.preventDefault();
        if (project && rosHealth?.available) {
          if (building) {
            setBottomTab("build");
          } else {
            void buildProject("project");
          }
        }
        return;
      }
      if (e.key === "F5") {
        e.preventDefault();
        if (
          project &&
          rosHealth?.available &&
          !building &&
          project.packages.length > 0
        ) {
          void runWholeProject();
        }
        return;
      }
      if (mod && key === "f") {
        e.preventDefault();
        if (project) setSearchOpen(true);
        return;
      }

      const tag = (document.activeElement as HTMLElement | null)?.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        mod ||
        e.shiftKey ||
        !project
      ) {
        return;
      }
      if (key === "n") {
        e.preventDefault();
        const pkgId = project.packages[0]?.id ?? addPackage("python");
        if (pkgId) addNode(pkgId);
      } else if (key === "t") {
        e.preventDefault();
        addChannel("topic");
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    project,
    rosHealth,
    building,
    errorCount,
    saveNow,
    openGeneratePreview,
    buildProject,
    runWholeProject,
    setBottomTab,
    addPackage,
    addNode,
    addChannel,
    handleOpenDevtools,
  ]);

  const canUndo = useProjectStore.temporal.getState().pastStates.length > 0;
  const canRedo = useProjectStore.temporal.getState().futureStates.length > 0;

  return (
    <div
      style={{ backgroundColor: "var(--bl-wm-gap)", color: "var(--bl-text)" }}
      className="flex h-full w-full flex-col gap-[2px] p-[2px] select-none"
    >
      {/* Blender Top Bar (`30px` dense header) */}
      <header
        style={{ backgroundColor: "var(--bl-header-bg)" }}
        className="flex h-[30px] shrink-0 items-center justify-between gap-2 rounded-[3px] px-2"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          {/* Technical Editor Type Badge */}
          <div className="flex items-center gap-1.5 pr-1">
            <span className="flex h-[20px] w-[20px] items-center justify-center rounded-[3px] border border-[var(--bl-btn-border)] bg-[var(--bl-btn-bg)] text-[var(--bl-text-hi)]">
              <Network className="h-3.5 w-3.5 text-[#ed9e5c]" />
            </span>
            <span className="text-[12px] font-semibold tracking-tight text-[var(--bl-text-hi)]">
              RosForge
            </span>
          </div>

          {/* Joined Workspace + Save Group */}
          <div className="inline-flex items-center">
            <button
              type="button"
              onClick={() => setWorkspaceModalOpen(true)}
              title={project ? project.workspacePath : "Open or create workspace"}
              className={`bl-btn max-w-[190px] ${
                project ? "!rounded-r-none" : ""
              }`}
            >
              <FolderOpen className="h-3 w-3 shrink-0 text-[#ed9e5c]" />
              <span className="truncate font-mono text-[11px]">
                {project ? `${project.name}${dirty ? "*" : ""}` : "Open Workspace…"}
              </span>
            </button>
            {project && (
              <button
                type="button"
                disabled={saving || !dirty}
                onClick={() => void saveNow()}
                title="Save project (Ctrl+S)"
                className="bl-btn !rounded-l-none !border-l-0 !px-1.5"
              >
                <Save className="h-3 w-3" />
              </button>
            )}
          </div>

          {project && (
            <div className="inline-flex items-center">
              <button
                type="button"
                disabled={!canUndo}
                onClick={() => {
                  useProjectStore.temporal.getState().undo();
                  void useProjectStore.getState().runValidation();
                }}
                title="Undo (Ctrl+Z)"
                className="bl-btn !rounded-r-none !px-1.5"
              >
                <Undo2 className="h-3 w-3" />
              </button>
              <button
                type="button"
                disabled={!canRedo}
                onClick={() => {
                  useProjectStore.temporal.getState().redo();
                  void useProjectStore.getState().runValidation();
                }}
                title="Redo (Ctrl+Shift+Z)"
                className="bl-btn !rounded-none !border-l-0 !px-1.5"
              >
                <Redo2 className="h-3 w-3" />
              </button>
              <button
                type="button"
                disabled={layingOut}
                onClick={() => void handleAutoLayout()}
                title="Auto-layout node tree (ELK)"
                className="bl-btn !rounded-none !border-l-0"
              >
                <LayoutGrid className="h-3 w-3" />
                <span className="max-lg:hidden">Layout</span>
              </button>
              <button
                type="button"
                onClick={() => setSearchOpen(true)}
                title="Search node tree (Ctrl+F)"
                className="bl-btn !rounded-l-none !border-l-0 !px-1.5"
              >
                <Search className="h-3 w-3" />
              </button>
            </div>
          )}

          <div className="mx-0.5 h-3.5 w-px bg-black/35" />

          {/* Pipeline Actions: Generate | Sync | Build | Run */}
          <div className="flex items-center gap-1">
            <button
              type="button"
              disabled={!project || errorCount > 0}
              onClick={() => void openGeneratePreview()}
              title={
                !project
                  ? "Open a workspace first"
                  : errorCount > 0
                    ? `Blocked: fix ${errorCount} validation error(s) first`
                    : "Preview & Generate ROS 2 packages (Ctrl+G)"
              }
              className="bl-btn-primary"
            >
              <FileCode2 className="h-3 w-3" />
              <span className="max-lg:hidden">Generate</span>
            </button>

            <button
              type="button"
              disabled={!project || syncing}
              onClick={() => void syncWorkspaceNow()}
              title="Re-parse workspace source files into graph (Code → Graph sync)"
              className="bl-btn"
            >
              <RefreshCw className={`h-3 w-3 text-[#70b2ff] ${syncing ? "animate-spin" : ""}`} />
              <span className="max-lg:hidden">Sync</span>
            </button>

            <button
              type="button"
              disabled={!project || syncing}
              onClick={() => void handleImport()}
              title="Import existing ROS 2 packages (package.xml, setup.py, CMakeLists.txt, launch files) found in the workspace"
              className="bl-btn"
            >
              <Import className="h-3 w-3" />
              <span className="max-lg:hidden">Import</span>
            </button>

            <button
              type="button"
              disabled={!rosHealth?.available && !liveEnabled}
              onClick={() => setLiveEnabled(!liveEnabled)}
              aria-pressed={liveEnabled}
              title={
                rosHealth?.available
                  ? "Live view: poll the running ROS 2 graph and overlay it on the design"
                  : "Live view needs a sourced ROS 2 installation (see Prefs)"
              }
              className={liveEnabled ? "bl-btn-primary" : "bl-btn"}
            >
              <Activity className={`h-3 w-3 ${liveEnabled ? "" : "text-[#78f244]"}`} />
              <span className="max-lg:hidden">Live</span>
            </button>

            {/* Build Split Control */}
            <div ref={buildMenuRef} className="relative inline-flex">
              <button
                type="button"
                disabled={!project || !rosHealth?.available}
                onClick={() => {
                  if (building) {
                    void cancelBuild();
                  } else {
                    void buildProject("project");
                  }
                }}
                title={
                  !project
                    ? "Open a workspace first"
                    : !rosHealth?.available
                      ? "ROS 2 environment not detected"
                      : building
                        ? "Cancel active colcon build (SIGINT)"
                        : "Build project packages with colcon (Ctrl+B)"
                }
                className={`bl-btn !rounded-r-none ${
                  building ? "!border-[#d97706] !bg-[#5c3d14] !text-[#ffd599]" : ""
                }`}
              >
                {building ? (
                  <>
                    <Loader2 className="h-3 w-3 animate-spin" />
                    <span className="max-lg:hidden">Cancel</span>
                  </>
                ) : (
                  <>
                    <Hammer className="h-3 w-3 text-[#ed9e5c]" />
                    <span className="max-lg:hidden">Build</span>
                  </>
                )}
              </button>
              <button
                type="button"
                disabled={!project || !rosHealth?.available}
                onClick={() => {
                  setRunMenuOpen(false);
                  setBuildMenuOpen((v) => !v);
                }}
                aria-label="Build options"
                title="Build & Clean options"
                className="bl-btn !rounded-l-none !border-l-0 !px-1"
              >
                <ChevronDown className="h-3 w-3" />
              </button>

              {buildMenuOpen && project && (
                <div className="bl-menu absolute left-0 top-full z-50 mt-1 w-60 p-1">
                  <button
                    type="button"
                    disabled={building}
                    onClick={() => {
                      setBuildMenuOpen(false);
                      void buildProject("project");
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Hammer className="h-3 w-3 text-[#ed9e5c]" />
                      Build Project Packages
                    </span>
                    <span className="font-mono text-[10px] opacity-65">Ctrl+B</span>
                  </button>
                  <button
                    type="button"
                    disabled={building}
                    onClick={() => {
                      setBuildMenuOpen(false);
                      void buildProject("all");
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <PackageIcon className="h-3 w-3 text-[#70b2ff]" />
                      Build All Workspace Packages
                    </span>
                  </button>

                  {building && (
                    <button
                      type="button"
                      onClick={() => {
                        setBuildMenuOpen(false);
                        void cancelBuild();
                      }}
                      className="bl-menu-item text-[#ff7b86]"
                    >
                      <span className="inline-flex items-center gap-2">
                        <Square className="h-3 w-3" />
                        Cancel Active Build (SIGINT)
                      </span>
                    </button>
                  )}

                  <div className="my-1 border-t border-[var(--bl-input-border)]" />

                  <button
                    type="button"
                    disabled={building || project.packages.length === 0}
                    onClick={() => {
                      setBuildMenuOpen(false);
                      const names = project.packages.map((p) => p.name).join(", ");
                      if (
                        window.confirm(
                          `Remove build/ and install/ artifacts for project package(s): ${names}?`
                        )
                      ) {
                        void cleanWorkspace(false);
                      }
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Trash2 className="h-3 w-3 text-[#ff7b86]" />
                      Clean Project Packages…
                    </span>
                  </button>
                  <button
                    type="button"
                    disabled={building}
                    onClick={() => {
                      setBuildMenuOpen(false);
                      if (
                        window.confirm(
                          `Delete entire build/, install/, and log/ directories inside ${project.workspacePath}?`
                        )
                      ) {
                        void cleanWorkspace(true);
                      }
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Trash2 className="h-3 w-3 text-[#ff7b86]" />
                      Clean Entire Workspace…
                    </span>
                  </button>
                </div>
              )}
            </div>

            {/* Run Split Control */}
            <div ref={runMenuRef} className="relative inline-flex">
              <button
                type="button"
                disabled={
                  !project ||
                  !rosHealth?.available ||
                  building ||
                  project.packages.length === 0
                }
                onClick={() => void runWholeProject()}
                title={
                  !project
                    ? "Open a workspace first"
                    : !rosHealth?.available
                      ? "ROS 2 environment not detected"
                      : building
                        ? "Wait for active build to finish before running"
                        : project.packages.length === 0
                          ? "Add at least one package to run"
                          : "Run whole project via aggregated launch file (F5)"
                }
                className={`bl-btn !rounded-r-none ${
                  activeRunCount > 0 ? "!border-[#3c7d3e] !bg-[#264a28] !text-[#d9ffd9]" : ""
                }`}
              >
                <Play className="h-3 w-3 text-[#78f244]" />
                <span className="max-lg:hidden">Run</span>
                {activeRunCount > 0 && (
                  <span className="rounded-[2px] bg-[#78f244] px-1 font-mono text-[9.5px] font-bold text-[#141414]">
                    {activeRunCount}
                  </span>
                )}
              </button>
              <button
                type="button"
                disabled={!project || !rosHealth?.available || building}
                onClick={() => {
                  setBuildMenuOpen(false);
                  setRunMenuOpen((v) => !v);
                }}
                aria-label="Run targets"
                title="Choose launch target or single node"
                className="bl-btn !rounded-l-none !border-l-0 !px-1"
              >
                <ChevronDown className="h-3 w-3" />
              </button>

              {runMenuOpen && project && (
                <div className="bl-menu absolute left-0 top-full z-50 mt-1 max-h-[70vh] w-68 overflow-y-auto p-1">
                  <button
                    type="button"
                    disabled={building || project.packages.length === 0}
                    onClick={() => {
                      setRunMenuOpen(false);
                      void runWholeProject();
                    }}
                    className="bl-menu-item font-medium"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Play className="h-3 w-3 text-[#78f244]" />
                      Run Whole Project
                    </span>
                    <span className="font-mono text-[10px] opacity-65">F5</span>
                  </button>

                  {project.packages.length > 0 && (
                    <>
                      <div className="mt-1 px-2 pb-0.5 text-[9.5px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                        Package Launch Files
                      </div>
                      {project.packages.map((pkg) => (
                        <button
                          key={`launch-${pkg.id}`}
                          type="button"
                          disabled={building || pkg.nodes.length === 0}
                          onClick={() => {
                            setRunMenuOpen(false);
                            void runPackageLaunch(pkg);
                          }}
                          className="bl-menu-item"
                        >
                          <span className="inline-flex min-w-0 items-center gap-2">
                            <PackageIcon className="h-3 w-3 shrink-0 text-[#70b2ff]" />
                            <span className="truncate font-mono">{pkg.name}</span>
                          </span>
                          <span className="ml-2 shrink-0 font-mono text-[10px] opacity-65">
                            {pkg.nodes.length}n
                          </span>
                        </button>
                      ))}
                    </>
                  )}

                  {project.packages.some((p) => p.nodes.length > 0) && (
                    <>
                      <div className="mt-1 border-t border-[var(--bl-input-border)] px-2 pb-0.5 pt-1 text-[9.5px] font-semibold uppercase tracking-wider text-[var(--bl-text-dim)]">
                        Single Nodes (ros2 run)
                      </div>
                      {project.packages.flatMap((pkg) =>
                        pkg.nodes.map((node) => (
                          <button
                            key={`node-${node.id}`}
                            type="button"
                            disabled={building}
                            onClick={() => {
                              setRunMenuOpen(false);
                              void runSingleNode(pkg, node);
                            }}
                            className="bl-menu-item"
                          >
                            <span className="inline-flex min-w-0 items-center gap-2">
                              <Cpu className="h-3 w-3 shrink-0 text-[#63c763]" />
                              <span className="truncate font-mono">{node.name}</span>
                            </span>
                            <span className="ml-2 shrink-0 font-mono text-[10px] opacity-65">
                              {pkg.name}
                            </span>
                          </button>
                        ))
                      )}
                    </>
                  )}

                  <div className="mt-1 flex items-center justify-between border-t border-[var(--bl-input-border)] px-2 py-1 text-[10px] text-[var(--bl-text-muted)]">
                    <span>
                      Build before run:{" "}
                      <strong className="text-[var(--bl-text-hi)]">
                        {settings.buildBeforeRun ? "ON" : "OFF"}
                      </strong>
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setRunMenuOpen(false);
                        setSettingsOpen(true);
                      }}
                      className="text-[#70b2ff] hover:underline"
                    >
                      Prefs
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>

        {/* Right Header Cluster: ROS Status + Theme + Inspect + Preferences */}
        <div className="flex shrink-0 items-center gap-1.5">
          <div className="inline-flex h-[22px] items-center gap-1.5 rounded-[3px] border border-[var(--bl-input-border)] bg-[var(--bl-input-bg)] px-2 font-mono text-[10.5px]">
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                rosHealth?.available
                  ? "bg-[#78f244]"
                  : rosHealth
                    ? "bg-[#ffa028]"
                    : "bg-[#808080]"
              }`}
            />
            <span className="text-[var(--bl-text-muted)]">
              {rosHealth?.available
                ? `ros2:${rosHealth.rosDistro ?? "ok"}`
                : rosHealth
                  ? "ros2:missing"
                  : "ros2:…"}
            </span>
          </div>

          <div className="inline-flex items-center">
            <button
              type="button"
              onClick={() => void toggleTheme()}
              aria-label="Toggle theme"
              title={`Switch to ${settings.theme === "dark" ? "light" : "dark"} theme`}
              className="bl-btn !rounded-r-none !px-1.5"
            >
              {settings.theme === "dark" ? (
                <Sun className="h-3 w-3" />
              ) : (
                <Moon className="h-3 w-3" />
              )}
            </button>

            <div ref={inspectMenuRef} className="relative inline-flex">
              <button
                type="button"
                onClick={() => setInspectMenuOpen((v) => !v)}
                aria-label="Inspect & Debug tools"
                title="Web Inspector (F12) & Copy Debug Snapshot"
                className="bl-btn !rounded-none !border-l-0 !px-2"
              >
                {copiedSnapshot ? (
                  <Check className="h-3 w-3 text-[#78f244]" />
                ) : (
                  <Bug className="h-3 w-3" />
                )}
                <span className="max-lg:hidden">{copiedSnapshot ? "Copied" : "Debug"}</span>
              </button>

              {inspectMenuOpen && (
                <div className="bl-menu absolute right-0 top-full z-50 mt-1 w-56 p-1">
                  <button
                    type="button"
                    onClick={() => {
                      setInspectMenuOpen(false);
                      void handleOpenDevtools(false);
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Terminal className="h-3 w-3 text-[#70b2ff]" />
                      Open Web Inspector
                    </span>
                    <span className="font-mono text-[10px] opacity-65">F12</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setInspectMenuOpen(false);
                      void handleCopyDebugSnapshot();
                    }}
                    className="bl-menu-item"
                  >
                    <span className="inline-flex items-center gap-2">
                      <ClipboardCopy className="h-3 w-3 text-[#63c763]" />
                      Copy Debug Snapshot
                    </span>
                  </button>
                </div>
              )}
            </div>

            <button
              type="button"
              onClick={() => setSettingsOpen(true)}
              aria-label="Open settings"
              title="Preferences"
              className="bl-btn !rounded-l-none !border-l-0"
            >
              <SettingsIcon className="h-3 w-3" />
              <span className="max-lg:hidden">Prefs</span>
            </button>
          </div>
        </div>
      </header>

      <RosHealthBanner />

      {/* Blender Multi-Editor Area Grid (2px dark seams between independent rounded regions) */}
      <div className="flex min-h-0 flex-1 gap-[2px] overflow-hidden">
        <Palette />

        <div className="flex min-w-0 flex-1 flex-col gap-[2px] overflow-hidden">
          <main className="bl-area flex min-h-0 flex-1 overflow-hidden">
            <GraphCanvas
              searchOpen={searchOpen}
              onCloseSearch={() => setSearchOpen(false)}
            />
          </main>
          <BottomPanel />
        </div>

        <Inspector />
      </div>

      {/* Blender Status Bar (`22px` compact footer with keymap hints + workspace telemetry) */}
      <footer
        style={{ backgroundColor: "var(--bl-header-bg)" }}
        className="flex h-[22px] shrink-0 items-center justify-between gap-3 rounded-[3px] px-2.5 text-[10.5px] text-[var(--bl-text-muted)]"
      >
        <div className="flex min-w-0 items-center gap-2">
          <span
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${
              building
                ? "animate-pulse bg-[#ffa028]"
                : errorMessage || errorCount + buildErrorCount > 0
                  ? "bg-[#ff4d64]"
                  : bootstrapping || saving
                    ? "animate-pulse bg-[#70b2ff]"
                    : "bg-[#78f244]"
            }`}
          />
          <span className="truncate font-mono text-[10px]">
            {building
              ? "colcon build running…"
              : saving
                ? "saving .rosforge.json…"
                : errorMessage ??
                  (project
                    ? `${project.workspacePath}  |  ${
                        errorCount + buildErrorCount
                      } err, ${warningCount} warn`
                    : statusMessage)}
          </span>
        </div>

        <div className="hidden items-center gap-3 font-mono text-[10px] text-[var(--bl-text-dim)] lg:flex">
          <span>Shift+A Add</span>
          <span>N Node</span>
          <span>T Topic</span>
          <span>Ctrl+G Gen</span>
          <span>Ctrl+B Build</span>
          <span>F5 Run</span>
        </div>

        <div className="flex shrink-0 items-center gap-2.5 font-mono text-[10px]">
          {activeRunCount > 0 && (
            <button
              type="button"
              onClick={() => setBottomTab("run")}
              className="inline-flex items-center gap-1 rounded-[2px] bg-[#264a28] px-1.5 py-[1px] text-[#78f244] hover:bg-[#2f5c31]"
              title="View running processes"
            >
              <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-[#78f244]" />
              {activeRunCount} active
            </button>
          )}
          <span>DOM:{settings.rosDomainId}</span>
          <span>v{pingResult?.appVersion ?? "0.1.0"}</span>
        </div>
      </footer>

      <SettingsModal />
      <WorkspaceModal />
      <GeneratePreviewModal />
    </div>
  );
}
