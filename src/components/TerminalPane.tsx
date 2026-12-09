import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { RotateCw } from "lucide-react";
import {
  decodeBase64ToBytes,
  openExternalUrl,
  ptyKill,
  ptyResize,
  ptySpawn,
  ptyWrite,
} from "../lib/tauri";
import type { TerminalTab } from "../types";

interface TerminalPaneProps {
  tab: TerminalTab;
  isActive: boolean;
  onExit: (exitCode: number | null) => void;
  onRestart: () => void;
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

export function TerminalPane({
  tab,
  isActive,
  onExit,
  onRestart,
}: TerminalPaneProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const lastSizeRef = useRef<{ cols: number; rows: number }>({
    cols: 0,
    rows: 0,
  });
  const onExitRef = useRef(onExit);
  onExitRef.current = onExit;

  const syncSize = () => {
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

    const cols = term.cols;
    const rows = term.rows;
    if (
      cols > 1 &&
      rows > 1 &&
      (lastSizeRef.current.cols !== cols || lastSizeRef.current.rows !== rows)
    ) {
      lastSizeRef.current = { cols, rows };
      ptyResize(tab.id, cols, rows).catch(() => {});
    }
  };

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

    // Try WebGL acceleration, gracefully falling back to DOM renderer on context limits.
    try {
      const webglAddon = new WebglAddon();
      webglAddon.onContextLoss(() => {
        webglAddon.dispose();
      });
      term.loadAddon(webglAddon);
    } catch {
      // Default renderer works fine as fallback.
    }

    // Allow global app shortcuts to bubble while preserving terminal control keys.
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown") return true;

      const isMod = event.metaKey || (event.ctrlKey && event.shiftKey);
      if (event.metaKey) {
        const key = event.key.toLowerCase();
        if (key === "k") {
          term.clear();
          return false;
        }
        if (
          key === "t" ||
          key === "w" ||
          key === "o" ||
          (event.shiftKey && (key === "[" || key === "]")) ||
          (key >= "1" && key <= "9")
        ) {
          return false;
        }
      }

      if (isMod && event.key.toLowerCase() === "v") {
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
    let rafId = 0;

    // Fit once mounted, then spawn the Rust PTY session.
    rafId = window.requestAnimationFrame(() => {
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
          const bytes = decodeBase64ToBytes(event.data);
          term.write(bytes);
        } else if (event.kind === "exit") {
          term.write(
            `\r\n\x1b[90m[Processo encerrado${
              event.exitCode !== null ? ` com código ${event.exitCode}` : ""
            }]\x1b[0m\r\n`,
          );
          onExitRef.current(event.exitCode);
        }
      }).catch((err) => {
        if (!disposed) {
          term.write(`\r\n\x1b[31mErro ao iniciar PTY: ${String(err)}\x1b[0m\r\n`);
          onExitRef.current(1);
        }
      });

      if (isActive) {
        term.focus();
      }
    });

    const resizeObserver = new ResizeObserver(() => {
      if (disposed) return;
      window.cancelAnimationFrame(rafId);
      rafId = window.requestAnimationFrame(() => {
        if (!disposed) {
          syncSize();
        }
      });
    });
    resizeObserver.observe(container);

    return () => {
      disposed = true;
      window.cancelAnimationFrame(rafId);
      resizeObserver.disconnect();
      dataDisposable.dispose();
      term.dispose();
      termRef.current = null;
      fitAddonRef.current = null;
      ptyKill(tab.id).catch(() => {});
    };
    // Re-run only when tab identity or restartNonce changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab.id, tab.workspacePath, tab.restartNonce]);

  useEffect(() => {
    if (!isActive) return;
    const frame = window.requestAnimationFrame(() => {
      syncSize();
      termRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(frame);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive]);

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
            onClick={onRestart}
            className="inline-flex items-center gap-1.5 rounded-md bg-sky-500/15 px-2.5 py-1 font-medium text-sky-300 transition hover:bg-sky-500/25"
          >
            <RotateCw className="h-3.5 w-3.5" />
            Reiniciar terminal
          </button>
        </div>
      )}
    </div>
  );
}
