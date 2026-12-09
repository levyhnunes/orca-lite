import { memo, useCallback, useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { RotateCw } from "lucide-react";
import {
  openExternalUrl,
  ptyKill,
  ptyResize,
  ptySpawn,
  ptyWrite,
} from "../lib/tauri";
import { consumePreKilledTab, useAppStore } from "../store/useAppStore";
import type { TerminalTab } from "../types";

interface TerminalPaneProps {
  tab: TerminalTab;
  isActive: boolean;
}

const TERMINAL_THEME = {
  background: "#0d1015",
  foreground: "#e4e7ef",
  cursor: "#38bdf8",
  cursorAccent: "#0d1015",
  selectionBackground: "rgba(56, 189, 248, 0.28)",
  selectionInactiveBackground: "rgba(148, 163, 184, 0.18)",
  black: "#181c24",
  red: "#f87171",
  green: "#4ade80",
  yellow: "#facc15",
  blue: "#60a5fa",
  magenta: "#c084fc",
  cyan: "#22d3ee",
  white: "#e2e8f0",
  brightBlack: "#64748b",
  brightRed: "#fca5a5",
  brightGreen: "#86efac",
  brightYellow: "#fde047",
  brightBlue: "#93c5fd",
  brightMagenta: "#d8b4fe",
  brightCyan: "#67e8f9",
  brightWhite: "#f8fafc",
};

export const TerminalPane = memo(function TerminalPane({
  tab,
  isActive,
}: TerminalPaneProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const webglAddonRef = useRef<WebglAddon | null>(null);
  const resizeRafRef = useRef<number>(0);
  const lastSizeRef = useRef<{ cols: number; rows: number }>({
    cols: 0,
    rows: 0,
  });
  const isActiveRef = useRef(isActive);
  isActiveRef.current = isActive;

  const syncSize = useCallback(
    (focusAfter = false) => {
      const container = containerRef.current;
      const term = termRef.current;
      const fitAddon = fitAddonRef.current;
      if (!container || !term || !fitAddon) return;
      if (container.offsetWidth === 0 || container.offsetHeight === 0) return;

      try {
        fitAddon.fit();
      } catch {
        return;
      }

      const { cols, rows } = term;
      if (
        cols > 1 &&
        rows > 1 &&
        (lastSizeRef.current.cols !== cols || lastSizeRef.current.rows !== rows)
      ) {
        lastSizeRef.current = { cols, rows };
        ptyResize(tab.id, cols, rows).catch(() => {});
      }

      if (focusAfter) {
        term.focus();
      }
    },
    [tab.id],
  );

  const scheduleSyncSize = useCallback(
    (focusAfter = false) => {
      window.cancelAnimationFrame(resizeRafRef.current);
      resizeRafRef.current = window.requestAnimationFrame(() => {
        syncSize(focusAfter);
      });
    },
    [syncSize],
  );

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const term = new Terminal({
      cursorBlink: true,
      cursorStyle: "bar",
      fontFamily:
        '"JetBrains Mono", "SF Mono", "Fira Code", Menlo, Monaco, "Courier New", monospace',
      fontSize: 13,
      lineHeight: 1.25,
      scrollback: 10000,
      macOptionIsMeta: true,
      allowProposedApi: true,
      theme: TERMINAL_THEME,
    });

    const fitAddon = new FitAddon();
    const webLinksAddon = new WebLinksAddon((_event, uri) => {
      openExternalUrl(uri);
    });

    term.loadAddon(fitAddon);
    term.loadAddon(webLinksAddon);
    term.open(container);

    // Handle terminal-local keys; global app shortcuts are intercepted in capture phase by App.
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown") return true;
      const key = event.key.toLowerCase();

      if (event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
        if (key === "k") {
          term.clear();
          return false;
        }
        if (key === "v") {
          return false;
        }
      }

      if (event.ctrlKey && event.shiftKey && key === "v") {
        return false;
      }

      return true;
    });

    termRef.current = term;
    fitAddonRef.current = fitAddon;
    lastSizeRef.current = { cols: 0, rows: 0 };

    const dataDisposable = term.onData((data) => {
      ptyWrite(tab.id, data).catch(() => {});
    });

    let disposed = false;

    const spawnFrame = window.requestAnimationFrame(() => {
      if (disposed) return;
      try {
        fitAddon.fit();
      } catch {
        // Fallback dimensions if hidden at mount.
      }

      const initialCols = Math.max(term.cols || 80, 20);
      const initialRows = Math.max(term.rows || 24, 5);
      lastSizeRef.current = { cols: initialCols, rows: initialRows };

      ptySpawn(tab.id, tab.workspacePath, initialCols, initialRows, (event) => {
        if (disposed) return;
        if (event.kind === "data") {
          term.write(event.data);
        } else if (event.kind === "exit") {
          term.write(
            `\r\n\x1b[90m[Processo encerrado${
              event.exitCode !== null ? ` com código ${event.exitCode}` : ""
            }]\x1b[0m\r\n`,
          );
          useAppStore
            .getState()
            .markTabExited(tab.workspacePath, tab.id, event.exitCode);
        }
      }).catch((err) => {
        if (!disposed) {
          term.write(
            `\r\n\x1b[31mErro ao iniciar PTY: ${String(err)}\x1b[0m\r\n`,
          );
          useAppStore.getState().markTabExited(tab.workspacePath, tab.id, 1);
        }
      });

      if (isActiveRef.current) {
        term.focus();
      }
    });

    const resizeObserver = new ResizeObserver(() => {
      if (!disposed) {
        scheduleSyncSize(false);
      }
    });
    resizeObserver.observe(container);

    return () => {
      disposed = true;
      window.cancelAnimationFrame(spawnFrame);
      window.cancelAnimationFrame(resizeRafRef.current);
      resizeObserver.disconnect();
      dataDisposable.dispose();
      try {
        webglAddonRef.current?.dispose();
      } catch {
        // Ignore if WebGL context was already lost.
      }
      webglAddonRef.current = null;
      term.dispose();
      termRef.current = null;
      fitAddonRef.current = null;

      if (!consumePreKilledTab(tab.id)) {
        ptyKill(tab.id).catch(() => {});
      }
    };
  }, [tab.id, tab.workspacePath, tab.restartNonce, scheduleSyncSize]);

  // Keep at most one active WebGL context app-wide; coalesce resize + focus on activation.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;

    if (!isActive) {
      if (webglAddonRef.current) {
        try {
          webglAddonRef.current.dispose();
        } catch {
          // Ignore if already disposed on context loss.
        }
        webglAddonRef.current = null;
      }
      return;
    }

    if (!webglAddonRef.current) {
      try {
        const webgl = new WebglAddon();
        webgl.onContextLoss(() => {
          webgl.dispose();
          if (webglAddonRef.current === webgl) {
            webglAddonRef.current = null;
          }
        });
        term.loadAddon(webgl);
        webglAddonRef.current = webgl;
      } catch {
        // Default renderer works cleanly as fallback.
      }
    }

    scheduleSyncSize(true);
  }, [isActive, tab.restartNonce, scheduleSyncSize]);

  const handleRestart = () => {
    useAppStore.getState().restartTab(tab.workspacePath, tab.id);
  };

  return (
    <div
      className={`relative h-full w-full flex-col bg-[#0d1015] ${
        isActive ? "flex" : "hidden"
      }`}
    >
      <div ref={containerRef} className="min-h-0 flex-1 overflow-hidden" />
      {tab.status === "exited" && (
        <div className="flex items-center justify-between border-t border-zinc-800/80 bg-[#131720] px-4 py-2 text-xs text-zinc-400">
          <span>
            Shell encerrado
            {tab.exitCode !== null ? ` (código ${tab.exitCode})` : ""}.
          </span>
          <button
            type="button"
            onClick={handleRestart}
            className="inline-flex items-center gap-1.5 rounded-md bg-sky-500/15 px-2.5 py-1 font-medium text-sky-300 transition hover:bg-sky-500/25"
          >
            <RotateCw className="h-3.5 w-3.5" />
            Reiniciar terminal
          </button>
        </div>
      )}
    </div>
  );
});
