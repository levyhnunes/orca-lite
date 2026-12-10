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

    terminalSessions.attach(tab.id, tab.workspacePath, mountEl);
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
        <div className="flex items-center justify-between border-t border-line-subtle bg-header px-4 py-2 text-xs text-fg-muted">
          <span>
            Shell encerrado
            {tab.exitCode !== null ? ` (código ${tab.exitCode})` : ""}.
          </span>
          <button
            type="button"
            onClick={handleRestart}
            className="inline-flex items-center gap-1.5 rounded-md bg-accent-soft px-2.5 py-1 font-medium text-accent-text transition hover:bg-accent-soft-hover"
          >
            <RotateCw className="h-3.5 w-3.5" />
            Reiniciar terminal
          </button>
        </div>
      )}
    </div>
  );
});
