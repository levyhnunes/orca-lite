import { memo, useEffect, useRef } from "react";
import { RotateCw } from "lucide-react";
import { terminalSessions } from "../lib/terminalSessions";
import { useAppStore } from "../store/useAppStore";
import type { TerminalTab } from "../types";

interface TerminalViewportProps {
  tab: TerminalTab;
}

export const TerminalViewport = memo(function TerminalViewport({
  tab,
}: TerminalViewportProps) {
  const mountRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const mountEl = mountRef.current;
    if (!mountEl) return;

    // The title only matters for the first spawn; later renames go through
    // `terminalSessions.setTitle`, so it is deliberately not a dependency.
    terminalSessions.attach(tab.id, tab.workspacePath, tab.title, mountEl);
    return () => {
      terminalSessions.detach(tab.id);
    };
  }, [tab.id, tab.workspacePath]);

  const handleRestart = () => {
    useAppStore.getState().restartTab(tab.workspacePath, tab.id);
  };

  return (
    <div className="relative flex h-full w-full flex-col bg-terminal">
      <div
        ref={mountRef}
        className="min-h-0 flex-1 overflow-hidden pt-2 pr-2.5 pb-1.5 pl-3"
      />
      {tab.status === "exited" && (
        <div className="flex items-center justify-between border-t border-line-subtle bg-header px-3 py-1.5 text-[12px] text-fg-muted">
          <span>
            Terminal process exited
            {tab.exitCode !== null ? ` with code ${tab.exitCode}` : ""}.
          </span>
          <button
            type="button"
            onClick={handleRestart}
            className="inline-flex items-center gap-1.5 rounded-[2px] bg-accent px-2.5 py-1 text-[11.5px] font-medium text-accent-fg transition hover:bg-accent-hover"
          >
            <RotateCw className="h-3 w-3" />
            Restart Terminal
          </button>
        </div>
      )}
    </div>
  );
});
