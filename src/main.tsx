import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";
import { useProjectStore } from "./store/useProjectStore";

// Fire-and-forget handlers (`void someAction()`) would otherwise fail silently; surface them in the Info log.
window.addEventListener("error", (e) =>
  useProjectStore.getState().appendLog("error", `Uncaught: ${e.message}`)
);
window.addEventListener("unhandledrejection", (e) =>
  useProjectStore
    .getState()
    .appendLog("error", `Unhandled: ${e.reason instanceof Error ? e.reason.message : String(e.reason)}`)
);

interface ErrorBoundaryState {
  error: Error | null;
}

class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="flex h-full w-full flex-col items-center justify-center bg-slate-950 p-8 text-slate-100">
          <div className="max-w-2xl rounded-xl border border-rose-500/40 bg-slate-900 p-6 shadow-xl">
            <h1 className="text-lg font-semibold text-rose-400">
              RosForge UI Error
            </h1>
            <pre className="mt-3 max-h-80 overflow-auto rounded bg-slate-950 p-3 font-mono text-xs text-rose-200">
              {this.state.error.stack || this.state.error.message}
            </pre>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
