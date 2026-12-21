import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { AgentSessionTracker } from "./agentSignals";
import { IS_MAC } from "./shortcuts";
import {
  messagingRemoveTabs,
  messagingSetTabTitle,
  openExternalUrl,
  ptyKill,
  ptyResize,
  ptySpawn,
  ptyWrite,
} from "./tauri";
import type { AgentHookEvent, TabAgentState } from "../types";

const BACKGROUND_FLUSH_MS = 120;
const WHEEL_GESTURE_GAP_MS = 200;
// xterm CoreMouseButton.WHEEL / CoreMouseAction.UP|DOWN (const enums, not exported).
const MOUSE_BUTTON_WHEEL = 4;
const MOUSE_ACTION_UP = 0;
const MOUSE_ACTION_DOWN = 1;

// Mouse-tracking TUIs (Claude Code, vim, htop, tmux) typically scroll ~3 lines per wheel report.
const LINES_PER_MOUSE_REPORT = 3;
// On macOS, WKWebView sends small pixel deltas (~4-12px) for slow mouse wheel notches and ramps
// aggressively (80-250px+) via HID acceleration on fast spins. Apply gentle low-speed gain, then
// C1-smooth logarithmic compression above `knee` so fast wheel spins stay controllable.
const NORMAL_PIXEL_GAIN = IS_MAC ? 2.5 : 1;
const NORMAL_KNEE = 4;
const NORMAL_MAX_LINES = 16;

const TUI_PIXEL_GAIN = IS_MAC ? 1.8 : 1 / LINES_PER_MOUSE_REPORT;
const TUI_KNEE = 1;
const TUI_MAX_REPORTS = 4;

const FAST_SCROLL_MULTIPLIER = 3;

interface MouseReportCoords {
  col: number;
  row: number;
  x: number;
  y: number;
}

/**
 * Private xterm internals used by the wheel handler. xterm is pinned to ~5.5 in
 * package.json because of this; if a release renames them, the handler falls back
 * to xterm's native wheel behavior.
 */
interface XtermWheelInternals {
  screenElement: HTMLElement;
  _mouseService: {
    getMouseReportCoords(
      ev: MouseEvent,
      el: HTMLElement,
    ): MouseReportCoords | undefined;
  };
  coreMouseService: {
    readonly areMouseEventsActive: boolean;
    triggerMouseEvent(
      e: MouseReportCoords & {
        button: number;
        action: number;
        ctrl: boolean;
        alt: boolean;
        shift: boolean;
      },
    ): boolean;
  };
}

function resolveWheelInternals(term: Terminal): XtermWheelInternals | null {
  const core = (term as unknown as { _core?: Partial<XtermWheelInternals> })
    ._core;
  return core?.screenElement && core._mouseService && core.coreMouseService
    ? (core as XtermWheelInternals)
    : null;
}

/**
 * Linear up to `knee`, then C1-smooth logarithmic compression up to `max`.
 * Keeps slow/moderate scrolling responsive while taming macOS mouse-wheel acceleration spikes.
 */
function compressWheelMagnitude(
  magnitude: number,
  knee: number,
  max: number,
): number {
  if (magnitude <= knee) return magnitude;
  return Math.min(max, knee * (1 + Math.log(magnitude / knee)));
}

/**
 * Wheel handling, by terminal state:
 * - App enabled mouse tracking (Claude Code, htop, vim with mouse=a): convert wheel
 *   deltas into compressed wheel reports (accounting for TUIs scrolling ~3 lines per
 *   report) and cap bursts so fast mouse-wheel spins don't jump multiple screens.
 * - Alternate buffer without mouse tracking (less, man, vim): send one arrow key per
 *   line, like xterm does natively.
 * - Normal buffer: scrollLines() instead of DOM scrollTop, avoiding WKWebView's
 *   integer scrollTop truncation.
 * Maintains its own fractional accumulator, reset on gesture gaps, direction changes,
 * and mode switches, with an immediate 1-step response on fresh gestures/reversals.
 */
function createWheelHandler(term: Terminal): (ev: WheelEvent) => boolean {
  let core: XtermWheelInternals | null | undefined; // resolved on first event (after open)
  let lastWheelTime = -Infinity;
  let lastDirection = 0;
  let lastMouseTracking = false;
  let remainder = 0;

  return (ev) => {
    if (ev.ctrlKey) return false;
    if (ev.deltaY === 0 || ev.shiftKey) return true;

    if (core === undefined) core = resolveWheelInternals(term);
    if (!core) return true;

    const dir = Math.sign(ev.deltaY);
    const isMouseTracking = core.coreMouseService.areMouseEventsActive;
    const newGesture = ev.timeStamp - lastWheelTime > WHEEL_GESTURE_GAP_MS;
    const directionChanged = lastDirection !== 0 && dir !== lastDirection;
    const modeChanged = isMouseTracking !== lastMouseTracking;

    if (newGesture || directionChanged || modeChanged) {
      remainder = 0;
    }
    lastWheelTime = ev.timeStamp;
    lastDirection = dir;
    lastMouseTracking = isMouseTracking;

    const rows = Math.max(1, term.rows);
    const rowHeight =
      core.screenElement.clientHeight > 0
        ? core.screenElement.clientHeight / rows
        : (term.options.fontSize ?? 13) * (term.options.lineHeight ?? 1.25);

    const absDelta = Math.abs(ev.deltaY);
    const fastBoost = ev.altKey ? FAST_SCROLL_MULTIPLIER : 1;

    let step: number;
    let maxPerEvent: number;

    if (ev.deltaMode === WheelEvent.DOM_DELTA_PAGE) {
      maxPerEvent = isMouseTracking
        ? Math.max(1, Math.ceil(rows / LINES_PER_MOUSE_REPORT))
        : rows;
      step = Math.min(maxPerEvent, absDelta * maxPerEvent);
    } else {
      const knee = isMouseTracking ? TUI_KNEE : NORMAL_KNEE;
      const baseMax = isMouseTracking
        ? TUI_MAX_REPORTS
        : Math.min(NORMAL_MAX_LINES, rows);
      maxPerEvent = ev.altKey
        ? Math.min(baseMax * FAST_SCROLL_MULTIPLIER, rows)
        : baseMax;

      let rawUnits: number;
      if (ev.deltaMode === WheelEvent.DOM_DELTA_PIXEL) {
        const gain = isMouseTracking ? TUI_PIXEL_GAIN : NORMAL_PIXEL_GAIN;
        rawUnits = (absDelta * gain) / rowHeight;
      } else {
        // DOM_DELTA_LINE: deltaY is already expressed in lines.
        rawUnits = isMouseTracking
          ? absDelta / LINES_PER_MOUSE_REPORT
          : absDelta;
      }

      step = compressWheelMagnitude(rawUnits * fastBoost, knee, maxPerEvent);
    }

    remainder += dir * step;
    let units = Math.trunc(remainder);
    if (units === 0 && (newGesture || directionChanged)) {
      units = dir;
      remainder = 0;
    } else if (Math.abs(units) > maxPerEvent) {
      units = dir * maxPerEvent;
      remainder = 0;
    } else {
      remainder -= units;
    }

    if (ev.cancelable) ev.preventDefault();
    if (units === 0) return false;

    const count = Math.abs(units);

    if (!isMouseTracking) {
      if (term.buffer.active.type === "normal") {
        term.scrollLines(units);
      } else {
        const prefix = term.modes.applicationCursorKeysMode ? "\x1bO" : "\x1b[";
        term.input((prefix + (units < 0 ? "A" : "B")).repeat(count), true);
      }
      return false;
    }

    const pos = core._mouseService.getMouseReportCoords(ev, core.screenElement);
    if (!pos) return false;
    const action = units < 0 ? MOUSE_ACTION_UP : MOUSE_ACTION_DOWN;
    for (let i = 0; i < count; i++) {
      // Fresh object each iteration: xterm's triggerMouseEvent mutates col/row in place.
      core.coreMouseService.triggerMouseEvent({
        ...pos,
        button: MOUSE_BUTTON_WHEEL,
        action,
        ctrl: ev.ctrlKey,
        alt: ev.altKey,
        shift: ev.shiftKey,
      });
    }
    return false;
  };
}

export type ExitCallback = (
  workspacePath: string,
  tabId: string,
  exitCode: number | null,
) => void;

export const DEFAULT_TERMINAL_FONT_SIZE = 13;
const MIN_TERMINAL_FONT_SIZE = 8;
const MAX_TERMINAL_FONT_SIZE = 32;

/** Rounds and clamps a font size to the supported range; invalid values become the default. */
export function clampTerminalFontSize(size: unknown): number {
  if (typeof size !== "number" || !Number.isFinite(size)) {
    return DEFAULT_TERMINAL_FONT_SIZE;
  }
  return Math.min(
    MAX_TERMINAL_FONT_SIZE,
    Math.max(MIN_TERMINAL_FONT_SIZE, Math.round(size)),
  );
}

export type AgentStateChangeCallback = (
  tabId: string,
  workspacePath: string,
  nextState: TabAgentState | null,
) => void;

interface TerminalSession {
  tabId: string;
  workspacePath: string;
  /** Tab title, sent with each PTY spawn so agents can address the tab by name. */
  title: string;
  /** Typed into the first shell only (e.g. `grok\r` for an agent opened by a message). */
  initialInput: string | null;
  ptyId: string | null;
  hostEl: HTMLDivElement;
  term: Terminal;
  appliedTheme: ITheme;
  fitAddon: FitAddon;
  webglAddon: WebglAddon | null;
  opened: boolean;
  attached: boolean;
  disposed: boolean;
  resizeObserver: ResizeObserver | null;
  resizeRafId: number;
  lastSize: { cols: number; rows: number };
  pendingChunks: Uint8Array[];
  pendingBytes: number;
  flushHandle: number | null;
  flushMode: "raf" | "timer" | null;
  agentTracker: AgentSessionTracker;
}

class TerminalSessionManager {
  private sessions = new Map<string, TerminalSession>();
  private onExitCallback: ExitCallback | null = null;
  private onAgentStateChangeCallback: AgentStateChangeCallback | null = null;
  private currentTheme: ITheme = {};
  private currentFontSize = DEFAULT_TERMINAL_FONT_SIZE;

  /**
   * Pastes text into the attached (visible) terminal, the same way a clipboard paste
   * would (bracketed paste when the app enabled it). Returns false when none is attached.
   */
  pasteIntoActive(text: string): boolean {
    for (const session of this.sessions.values()) {
      if (session.disposed || !session.attached || !session.opened) continue;
      session.term.paste(text);
      session.term.focus();
      return true;
    }
    return false;
  }

  setExitHandler(cb: ExitCallback): void {
    this.onExitCallback = cb;
  }

  setAgentStateChangeHandler(cb: AgentStateChangeCallback): void {
    this.onAgentStateChangeCallback = cb;
  }

  private emitAgentStateIfChanged(
    session: TerminalSession,
    changed: boolean,
  ): void {
    if (!changed) return;
    this.onAgentStateChangeCallback?.(
      session.tabId,
      session.workspacePath,
      session.agentTracker.getState(),
    );
  }

  private resetAgentState(session: TerminalSession): void {
    this.emitAgentStateIfChanged(session, session.agentTracker.reset());
  }

  handleHookEvent(event: AgentHookEvent): void {
    const session = this.sessions.get(event.tabId);
    if (!session || session.disposed || !session.ptyId) return;
    if (event.ptyId && session.ptyId !== event.ptyId) return;
    this.emitAgentStateIfChanged(
      session,
      session.agentTracker.handleHookEvent(event),
    );
  }

  dismissDone(tabId: string): void {
    const session = this.sessions.get(tabId);
    if (!session || session.disposed) return;
    this.emitAgentStateIfChanged(session, session.agentTracker.dismissDone());
  }

  /**
   * Applies the font size to the attached terminal now (refitting it and resizing its PTY);
   * detached terminals pick it up lazily on attach, like the theme.
   */
  setFontSize(size: number): void {
    if (this.currentFontSize === size) return;
    this.currentFontSize = size;
    for (const session of this.sessions.values()) {
      if (session.disposed || !session.attached) continue;
      session.term.options.fontSize = size;
      this.scheduleSyncSize(session, false);
    }
  }

  setTheme(theme: ITheme): void {
    if (this.currentTheme === theme) return;
    this.currentTheme = theme;
    for (const session of this.sessions.values()) {
      if (session.disposed || !session.attached) continue;
      session.term.options.theme = theme;
      session.appliedTheme = theme;
    }
  }

  private getOrCreate(
    tabId: string,
    workspacePath: string,
    title: string,
  ): TerminalSession {
    const existing = this.sessions.get(tabId);
    if (existing && !existing.disposed) {
      return existing;
    }

    const hostEl = document.createElement("div");
    hostEl.style.width = "100%";
    hostEl.style.height = "100%";
    hostEl.style.overflow = "hidden";

    const term = new Terminal({
      cursorBlink: true,
      cursorStyle: "bar",
      fontFamily:
        '"JetBrains Mono", "SF Mono", "Fira Code", Menlo, Monaco, "Courier New", monospace',
      fontSize: this.currentFontSize,
      lineHeight: 1.25,
      scrollback: 10000,
      scrollSensitivity: IS_MAC ? 2 : 1,
      fastScrollSensitivity: FAST_SCROLL_MULTIPLIER,
      smoothScrollDuration: 0,
      macOptionIsMeta: true,
      allowProposedApi: true,
      theme: this.currentTheme,
      // OSC 8 hyperlinks (e.g. links printed by gh / Claude Code). Without this,
      // xterm falls back to a window.confirm() "potentially dangerous" prompt.
      linkHandler: {
        activate: (event, uri) => openTerminalLink(event, uri),
        allowNonHttpProtocols: false,
      },
    });

    const openTerminalLink = (event: MouseEvent, uri: string) => {
      if (event.button !== 0 || term.hasSelection()) return;
      if (!/^https?:\/\//i.test(uri)) return;
      void openExternalUrl(uri);
    };

    const fitAddon = new FitAddon();
    const webLinksAddon = new WebLinksAddon(openTerminalLink);
    term.loadAddon(fitAddon);
    term.loadAddon(webLinksAddon);

    // Handle terminal-local keys; global Cmd shortcuts are intercepted in capture phase by App.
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

    const session: TerminalSession = {
      tabId,
      workspacePath,
      title,
      initialInput: null,
      ptyId: null,
      hostEl,
      term,
      appliedTheme: this.currentTheme,
      fitAddon,
      webglAddon: null,
      opened: false,
      attached: false,
      disposed: false,
      resizeObserver: null,
      resizeRafId: 0,
      lastSize: { cols: 0, rows: 0 },
      pendingChunks: [],
      pendingBytes: 0,
      flushHandle: null,
      flushMode: null,
      agentTracker: new AgentSessionTracker(),
    };

    term.attachCustomWheelEventHandler(createWheelHandler(term));

    term.onData((data) => {
      if (!session.disposed && session.ptyId) {
        ptyWrite(session.ptyId, data).catch(() => {});
      }
    });

    // Track only real human keyboard input (never mouse tracking, focus reports,
    // or terminal DSR/DA query responses that also pass through term.onData).
    term.onKey(({ key, domEvent }) => {
      if (session.disposed) return;
      if (
        domEvent.key === "Shift" ||
        domEvent.key === "Control" ||
        domEvent.key === "Alt" ||
        domEvent.key === "Meta" ||
        domEvent.key === "CapsLock"
      ) {
        return;
      }
      const submittedEnter =
        key === "\r" || key === "\n" || domEvent.key === "Enter";
      const interrupted =
        domEvent.key === "Escape" ||
        (domEvent.ctrlKey && domEvent.key.toLowerCase() === "c");
      this.emitAgentStateIfChanged(
        session,
        session.agentTracker.handleUserKey(submittedEnter, interrupted),
      );
    });

    // Event-driven fallback signals for CLI agents without hooks configured.
    term.parser.registerOscHandler(9, (data) => {
      if (!session.disposed && session.ptyId) {
        this.emitAgentStateIfChanged(
          session,
          session.agentTracker.handleOsc9(data),
        );
      }
      return true;
    });

    term.parser.registerOscHandler(777, (data) => {
      if (!session.disposed && session.ptyId) {
        this.emitAgentStateIfChanged(
          session,
          session.agentTracker.handleOsc777(data),
        );
      }
      return true;
    });

    term.onTitleChange((title) => {
      if (!session.disposed && session.ptyId) {
        this.emitAgentStateIfChanged(
          session,
          session.agentTracker.handleTitleChange(title),
        );
      }
    });

    term.onBell(() => {
      if (!session.disposed && session.ptyId) {
        this.emitAgentStateIfChanged(
          session,
          session.agentTracker.handleBell(session.attached),
        );
      }
    });

    this.sessions.set(tabId, session);
    return session;
  }

  private clearScheduledFlush(session: TerminalSession): void {
    if (session.flushHandle === null) return;
    if (session.flushMode === "raf") {
      window.cancelAnimationFrame(session.flushHandle);
    } else if (session.flushMode === "timer") {
      window.clearTimeout(session.flushHandle);
    }
    session.flushHandle = null;
    session.flushMode = null;
  }

  private enqueueOutput(session: TerminalSession, data: Uint8Array): void {
    if (session.disposed || data.length === 0) return;

    session.pendingChunks.push(data);
    session.pendingBytes += data.length;

    if (session.attached) {
      if (session.flushMode === "timer") {
        this.clearScheduledFlush(session);
      }
      if (session.flushHandle === null) {
        session.flushMode = "raf";
        session.flushHandle = window.requestAnimationFrame(() => {
          this.flushOutput(session);
        });
      }
    } else if (session.flushHandle === null) {
      session.flushMode = "timer";
      session.flushHandle = window.setTimeout(() => {
        this.flushOutput(session);
      }, BACKGROUND_FLUSH_MS);
    }
  }

  private flushOutput(session: TerminalSession): void {
    this.clearScheduledFlush(session);
    if (
      session.disposed ||
      !session.opened ||
      session.pendingChunks.length === 0
    ) {
      return;
    }

    const chunks = session.pendingChunks;
    const totalBytes = session.pendingBytes;
    session.pendingChunks = [];
    session.pendingBytes = 0;

    if (chunks.length === 1) {
      session.term.write(chunks[0]);
      return;
    }

    const merged = new Uint8Array(totalBytes);
    let offset = 0;
    for (const chunk of chunks) {
      merged.set(chunk, offset);
      offset += chunk.length;
    }
    session.term.write(merged);
  }

  private syncSize(session: TerminalSession, focusAfter = false): void {
    if (session.disposed || !session.attached || !session.opened) return;
    if (session.hostEl.offsetWidth === 0 || session.hostEl.offsetHeight === 0) {
      return;
    }

    try {
      session.fitAddon.fit();
    } catch {
      return;
    }

    const { cols, rows } = session.term;
    if (
      cols > 1 &&
      rows > 1 &&
      (session.lastSize.cols !== cols || session.lastSize.rows !== rows)
    ) {
      session.lastSize = { cols, rows };
      if (session.ptyId) {
        ptyResize(session.ptyId, cols, rows).catch(() => {});
      }
    }

    if (focusAfter) {
      session.term.focus();
    }
  }

  private scheduleSyncSize(session: TerminalSession, focusAfter = false): void {
    window.cancelAnimationFrame(session.resizeRafId);
    session.resizeRafId = window.requestAnimationFrame(() => {
      this.syncSize(session, focusAfter);
    });
  }

  private attachWebgl(session: TerminalSession): void {
    if (session.webglAddon || session.disposed || !session.opened) return;
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => {
        try {
          webgl.dispose();
        } catch {
          // Ignore double-dispose on context loss.
        }
        if (session.webglAddon === webgl) {
          session.webglAddon = null;
        }
      });
      session.term.loadAddon(webgl);
      session.webglAddon = webgl;
    } catch {
      // Fallback gracefully to default DOM renderer.
    }
  }

  private disposeWebgl(session: TerminalSession): void {
    if (!session.webglAddon) return;
    const webgl = session.webglAddon;
    session.webglAddon = null;
    try {
      webgl.dispose();
    } catch {
      // Ignore if context was already lost.
    }
  }

  private spawnPty(session: TerminalSession): void {
    const ptyId = `pty_${crypto.randomUUID()}`;
    session.ptyId = ptyId;

    const cols = Math.max(session.term.cols || 80, 20);
    const rows = Math.max(session.term.rows || 24, 5);
    session.lastSize = { cols, rows };

    const initialInput = session.initialInput;
    session.initialInput = null;

    ptySpawn(
      ptyId,
      session.tabId,
      session.workspacePath,
      session.title,
      initialInput,
      cols,
      rows,
      (event) => {
      if (session.disposed || session.ptyId !== ptyId) return;

      if (event.kind === "data") {
        this.enqueueOutput(session, event.data);
      } else if (event.kind === "exit") {
        session.ptyId = null;
        this.resetAgentState(session);
        this.flushOutput(session);
        session.term.write(
          `\r\n\x1b[90m[Process exited${
            event.exitCode !== null ? ` with code ${event.exitCode}` : ""
          }]\x1b[0m\r\n`,
        );
        this.onExitCallback?.(
          session.workspacePath,
          session.tabId,
          event.exitCode,
        );
      }
    }).catch((err) => {
      if (session.disposed || session.ptyId !== ptyId) return;
      session.ptyId = null;
      this.resetAgentState(session);
      session.term.write(
        `\r\n\x1b[31mFailed to start PTY: ${String(err)}\x1b[0m\r\n`,
      );
      this.onExitCallback?.(session.workspacePath, session.tabId, 1);
    });
  }

  attach(
    tabId: string,
    workspacePath: string,
    title: string,
    mountEl: HTMLElement,
  ): void {
    const session = this.getOrCreate(tabId, workspacePath, title);

    if (session.hostEl.parentElement !== mountEl) {
      mountEl.replaceChildren(session.hostEl);
    }
    session.attached = true;

    if (!session.opened) {
      session.term.open(session.hostEl);
      session.opened = true;
      try {
        session.fitAddon.fit();
      } catch {
        // Fallback dimensions handled in spawnPty.
      }
      if (!session.ptyId) {
        this.spawnPty(session);
      }
    } else {
      this.flushOutput(session);
    }

    if (session.appliedTheme !== this.currentTheme) {
      session.term.options.theme = this.currentTheme;
      session.appliedTheme = this.currentTheme;
    }
    if (session.term.options.fontSize !== this.currentFontSize) {
      session.term.options.fontSize = this.currentFontSize;
    }

    this.attachWebgl(session);

    session.resizeObserver?.disconnect();
    session.resizeObserver = new ResizeObserver(() => {
      if (!session.disposed && session.attached) {
        this.scheduleSyncSize(session, false);
      }
    });
    session.resizeObserver.observe(mountEl);

    this.scheduleSyncSize(session, true);
  }

  detach(tabId: string): void {
    const session = this.sessions.get(tabId);
    if (!session || session.disposed) return;

    session.attached = false;
    window.cancelAnimationFrame(session.resizeRafId);
    session.resizeObserver?.disconnect();
    session.resizeObserver = null;
    this.disposeWebgl(session);

    if (session.flushMode === "raf") {
      this.clearScheduledFlush(session);
      if (session.pendingChunks.length > 0) {
        session.flushMode = "timer";
        session.flushHandle = window.setTimeout(() => {
          this.flushOutput(session);
        }, BACKGROUND_FLUSH_MS);
      }
    }

    session.hostEl.remove();
  }

  restart(tabId: string): void {
    const session = this.sessions.get(tabId);
    if (!session || session.disposed) return;

    const oldPtyId = session.ptyId;
    session.ptyId = null;
    if (oldPtyId) {
      ptyKill(oldPtyId).catch(() => {});
    }

    this.clearScheduledFlush(session);
    session.pendingChunks = [];
    session.pendingBytes = 0;
    this.resetAgentState(session);

    if (session.opened) {
      session.term.reset();
      try {
        session.fitAddon.fit();
      } catch {
        // Ignore if currently detached.
      }
    }

    this.spawnPty(session);
    if (session.attached) {
      session.term.focus();
    }
  }

  /**
   * Starts a tab's shell without showing it, then types `initialInput` into it. Used when
   * an agent message opens another agent: the xterm stays unopened (no DOM, no WebGL)
   * until the user views the tab, and `attach` reuses the running PTY.
   */
  spawnDetached(
    tabId: string,
    workspacePath: string,
    title: string,
    initialInput: string,
  ): void {
    const session = this.getOrCreate(tabId, workspacePath, title);
    if (session.ptyId) return;
    session.initialInput = initialInput;
    this.spawnPty(session);
  }

  /** The user renamed a tab: keep the title for the next spawn and tell the messaging hub. */
  setTitle(tabId: string, title: string): void {
    const session = this.sessions.get(tabId);
    if (!session || session.disposed) return;
    session.title = title;
    messagingSetTabTitle(tabId, title).catch(() => {});
  }

  async destroy(tabId: string): Promise<void> {
    const session = this.sessions.get(tabId);
    if (!session) return;

    this.sessions.delete(tabId);
    messagingRemoveTabs([tabId]).catch(() => {});
    session.disposed = true;
    session.attached = false;

    const ptyId = session.ptyId;
    session.ptyId = null;
    this.resetAgentState(session);

    this.clearScheduledFlush(session);
    session.pendingChunks = [];
    session.pendingBytes = 0;
    this.resetAgentState(session);
    window.cancelAnimationFrame(session.resizeRafId);
    session.resizeObserver?.disconnect();
    session.resizeObserver = null;
    this.disposeWebgl(session);
    session.term.dispose();
    session.hostEl.remove();

    if (ptyId) {
      await ptyKill(ptyId).catch(() => {});
    }
  }

  async destroyMany(tabIds: string[]): Promise<void> {
    await Promise.all(tabIds.map((id) => this.destroy(id)));
  }
}

export const terminalSessions = new TerminalSessionManager();
