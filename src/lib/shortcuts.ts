export const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent);

export type ShortcutCategory = "Navigation" | "Tabs" | "Workspace" | "View";

export type ShortcutActionId =
  | "prevWorktree"
  | "nextWorktree"
  | "prevProject"
  | "nextProject"
  | "newTab"
  | "closeTab"
  | "prevTab"
  | "nextTab"
  | "addProject"
  | "openProjectFilter"
  | "toggleGitPanel"
  | "toggleSidebar"
  | "zoomIn"
  | "zoomOut"
  | "zoomReset"
  | "openShortcuts";

export type ShortcutHintTarget =
  | ShortcutActionId
  | "worktreeNav"
  | "projectNav";

/**
 * User keybinding overrides keyed by action id.
 * - Absent key: use platform default
 * - `string`: custom canonical chord (e.g. "Meta+Shift+G", "Ctrl+Alt+ArrowUp")
 * - `null`: explicitly disabled/unassigned
 */
export type KeybindingsMap = Partial<Record<ShortcutActionId, string | null>>;

export type GlobalShortcut =
  | { type: ShortcutActionId }
  | { type: "selectTab"; index: number };

export interface ShortcutDefinition {
  id: ShortcutActionId;
  label: string;
  category: ShortcutCategory;
  defaultMac: string;
  defaultOther: string;
}

export interface ParsedChord {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  key: string;
}

export const SHORTCUT_CATEGORIES: readonly ShortcutCategory[] = [
  "Navigation",
  "Tabs",
  "Workspace",
  "View",
];

export const SHORTCUT_DEFINITIONS: readonly ShortcutDefinition[] = [
  // Navigation
  {
    id: "prevWorktree",
    label: "Previous Worktree",
    category: "Navigation",
    defaultMac: "Meta+Alt+ArrowUp",
    defaultOther: "Ctrl+Alt+ArrowUp",
  },
  {
    id: "nextWorktree",
    label: "Next Worktree",
    category: "Navigation",
    defaultMac: "Meta+Alt+ArrowDown",
    defaultOther: "Ctrl+Alt+ArrowDown",
  },
  {
    id: "prevProject",
    label: "Previous Project",
    category: "Navigation",
    defaultMac: "Meta+Shift+ArrowUp",
    defaultOther: "Ctrl+Shift+ArrowUp",
  },
  {
    id: "nextProject",
    label: "Next Project",
    category: "Navigation",
    defaultMac: "Meta+Shift+ArrowDown",
    defaultOther: "Ctrl+Shift+ArrowDown",
  },

  // Tabs
  {
    id: "newTab",
    label: "New Terminal Tab",
    category: "Tabs",
    defaultMac: "Meta+T",
    defaultOther: "Ctrl+Shift+T",
  },
  {
    id: "closeTab",
    label: "Close Active Tab",
    category: "Tabs",
    defaultMac: "Meta+W",
    defaultOther: "Ctrl+Shift+W",
  },
  {
    id: "prevTab",
    label: "Previous Terminal Tab",
    category: "Tabs",
    defaultMac: "Meta+Shift+BracketLeft",
    defaultOther: "Ctrl+Shift+BracketLeft",
  },
  {
    id: "nextTab",
    label: "Next Terminal Tab",
    category: "Tabs",
    defaultMac: "Meta+Shift+BracketRight",
    defaultOther: "Ctrl+Shift+BracketRight",
  },

  // Workspace
  {
    id: "addProject",
    label: "Open Project Folder",
    category: "Workspace",
    defaultMac: "Meta+O",
    defaultOther: "Ctrl+Shift+O",
  },
  {
    id: "openProjectFilter",
    label: "Filter Explorer Projects",
    category: "Workspace",
    defaultMac: "Meta+P",
    defaultOther: "Ctrl+Shift+P",
  },
  {
    id: "toggleGitPanel",
    label: "Toggle Source Control",
    category: "Workspace",
    defaultMac: "Meta+Shift+G",
    defaultOther: "Ctrl+Shift+G",
  },

  // View
  {
    id: "toggleSidebar",
    label: "Toggle Primary Side Bar",
    category: "View",
    defaultMac: "Meta+B",
    defaultOther: "Ctrl+Shift+B",
  },
  {
    id: "zoomIn",
    label: "Zoom Terminal In",
    category: "View",
    defaultMac: "Meta+Equal",
    defaultOther: "Ctrl+Equal",
  },
  {
    id: "zoomOut",
    label: "Zoom Terminal Out",
    category: "View",
    defaultMac: "Meta+Minus",
    defaultOther: "Ctrl+Minus",
  },
  {
    id: "zoomReset",
    label: "Reset Terminal Zoom",
    category: "View",
    defaultMac: "Meta+Digit0",
    defaultOther: "Ctrl+Digit0",
  },
  {
    id: "openShortcuts",
    label: "Keyboard Shortcuts",
    category: "View",
    defaultMac: "Meta+Slash",
    defaultOther: "Ctrl+Shift+Slash",
  },
];

const DEFINITION_BY_ID: Record<ShortcutActionId, ShortcutDefinition> =
  Object.fromEntries(
    SHORTCUT_DEFINITIONS.map((def) => [def.id, def]),
  ) as Record<ShortcutActionId, ShortcutDefinition>;

export function isShortcutActionId(value: string): value is ShortcutActionId {
  return value in DEFINITION_BY_ID;
}

export function getShortcutDefinition(
  actionId: ShortcutActionId,
): ShortcutDefinition {
  return DEFINITION_BY_ID[actionId];
}

export function getDefaultChord(
  actionId: ShortcutActionId,
  isMac = IS_MAC,
): string {
  const def = DEFINITION_BY_ID[actionId];
  return isMac ? def.defaultMac : def.defaultOther;
}

export function getEffectiveChord(
  actionId: ShortcutActionId,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): string | null {
  if (overrides && actionId in overrides) {
    const value = overrides[actionId];
    return value === undefined ? getDefaultChord(actionId, isMac) : value;
  }
  return getDefaultChord(actionId, isMac);
}

const VALID_SPECIAL_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Equal",
  "Minus",
  "BracketLeft",
  "BracketRight",
  "Slash",
  "Backslash",
  "Backquote",
  "Comma",
  "Period",
  "Semicolon",
  "Quote",
  "Space",
  "Tab",
  "Enter",
  "Backspace",
  "Delete",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  "F1",
  "F2",
  "F3",
  "F4",
  "F5",
  "F6",
  "F7",
  "F8",
  "F9",
  "F10",
  "F11",
  "F12",
]);

function isValidKeyToken(token: string): boolean {
  if (token.length === 1 && token >= "A" && token <= "Z") return true;
  if (/^Digit[0-9]$/.test(token)) return true;
  return VALID_SPECIAL_KEYS.has(token);
}

export function serializeChord(chord: ParsedChord): string {
  const parts: string[] = [];
  if (chord.ctrl) parts.push("Ctrl");
  if (chord.alt) parts.push("Alt");
  if (chord.shift) parts.push("Shift");
  if (chord.meta) parts.push("Meta");
  parts.push(chord.key);
  return parts.join("+");
}

export function parseChord(raw: string): ParsedChord | null {
  if (typeof raw !== "string" || !raw.trim()) return null;
  const parts = raw.split("+").filter(Boolean);
  if (parts.length === 0) return null;

  let ctrl = false;
  let alt = false;
  let shift = false;
  let meta = false;
  let key: string | null = null;

  for (const part of parts) {
    if (part === "Ctrl") ctrl = true;
    else if (part === "Alt") alt = true;
    else if (part === "Shift") shift = true;
    else if (part === "Meta") meta = true;
    else if (key === null && isValidKeyToken(part)) key = part;
    else return null;
  }

  if (!key) return null;
  return { ctrl, alt, shift, meta, key };
}

export function hasPrimaryModifier(chord: ParsedChord): boolean {
  return chord.meta || chord.ctrl || chord.alt;
}

export function sanitizeKeybindings(raw: unknown): KeybindingsMap {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
  const result: KeybindingsMap = {};
  for (const [id, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!isShortcutActionId(id)) continue;
    if (value === null) {
      result[id] = null;
      continue;
    }
    if (typeof value === "string") {
      const parsed = parseChord(value);
      if (parsed && hasPrimaryModifier(parsed)) {
        const canonical = serializeChord(parsed);
        if (canonical !== getDefaultChord(id)) {
          result[id] = canonical;
        }
      }
    }
  }
  return result;
}

const BARE_MODIFIER_KEYS = new Set([
  "Shift",
  "Control",
  "Alt",
  "Meta",
  "CapsLock",
  "OS",
  "AltGraph",
]);

function extractKeyTokenFromEvent(e: KeyboardEvent): string | null {
  if (BARE_MODIFIER_KEYS.has(e.key) || e.key === "Escape") return null;

  const code = e.code;

  // Map numpad equivalents to primary keys
  if (code === "NumpadAdd") return "Equal";
  if (code === "NumpadSubtract") return "Minus";
  if (code === "NumpadDivide") return "Slash";
  if (/^Numpad[0-9]$/.test(code)) return `Digit${code.slice(6)}`;

  // ABNT2 / ISO keyboards may place "/" on IntlRo
  if (code === "IntlRo" && (e.key === "/" || e.key === "?")) return "Slash";

  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code;
  if (VALID_SPECIAL_KEYS.has(code)) return code;

  // Fallback by logical key for non-US layouts
  const key = e.key;
  if (key === "+" || key === "=") return "Equal";
  if (key === "-") return "Minus";
  if (key === "[" || key === "{") return "BracketLeft";
  if (key === "]" || key === "}") return "BracketRight";
  if (key === "/" || key === "?") return "Slash";
  if (key === "\\" || key === "|") return "Backslash";
  if (key === "`" || key === "~") return "Backquote";
  if (key === "," || key === "<") return "Comma";
  if (key === "." || key === ">") return "Period";
  if (key === ";" || key === ":") return "Semicolon";
  if (key === "'" || key === '"') return "Quote";
  if (key === " ") return "Space";
  if (key.length === 1 && key >= "a" && key <= "z") return key.toUpperCase();
  if (key.length === 1 && key >= "A" && key <= "Z") return key;
  if (key.length === 1 && key >= "0" && key <= "9") return `Digit${key}`;
  if (VALID_SPECIAL_KEYS.has(key)) return key;

  return null;
}

/** Converts a KeyboardEvent into a canonical chord string for recording. */
export function eventToChord(e: KeyboardEvent): string | null {
  const key = extractKeyTokenFromEvent(e);
  if (!key) return null;
  return serializeChord({
    ctrl: e.ctrlKey,
    alt: e.altKey,
    shift: e.shiftKey,
    meta: e.metaKey,
    key,
  });
}

function eventMatchesChord(
  e: KeyboardEvent,
  chord: ParsedChord,
  actionId: ShortcutActionId,
): boolean {
  if (
    e.ctrlKey !== chord.ctrl ||
    e.altKey !== chord.alt ||
    e.metaKey !== chord.meta
  ) {
    return false;
  }

  // For zoomIn on Equal/Plus, allow Shift+Equal ("+") regardless of whether the binding includes Shift.
  const allowOptionalShiftForPlus =
    actionId === "zoomIn" &&
    chord.key === "Equal" &&
    !chord.shift &&
    e.shiftKey &&
    (e.code === "Equal" || e.code === "NumpadAdd" || e.key === "+");

  if (e.shiftKey !== chord.shift && !allowOptionalShiftForPlus) {
    return false;
  }

  const eventKey = extractKeyTokenFromEvent(e);
  if (eventKey === chord.key) return true;

  // Secondary check by logical key for layout-shifted punctuation (e.g. ABNT2 '[' or '/').
  if (chord.key === "BracketLeft" && (e.key === "[" || e.key === "{")) {
    return true;
  }
  if (chord.key === "BracketRight" && (e.key === "]" || e.key === "}")) {
    return true;
  }
  if (chord.key === "Slash" && (e.key === "/" || e.key === "?")) {
    return true;
  }
  if (chord.key === "Equal" && (e.key === "=" || e.key === "+")) {
    return true;
  }
  if (chord.key === "Minus" && e.key === "-") {
    return true;
  }

  return false;
}

export function matchGlobalShortcut(
  e: KeyboardEvent,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): GlobalShortcut | null {
  if (!e.metaKey && !e.ctrlKey && !e.altKey) return null;

  for (const def of SHORTCUT_DEFINITIONS) {
    const raw = getEffectiveChord(def.id, overrides, isMac);
    if (!raw) continue;
    const parsed = parseChord(raw);
    if (!parsed) continue;
    if (eventMatchesChord(e, parsed, def.id)) {
      return { type: def.id };
    }
  }

  // Grouped tab index shortcut: Cmd+1..9 on macOS, Alt+1..9 on Windows/Linux.
  const selectTabModMatches = isMac
    ? e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey
    : e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey;

  if (selectTabModMatches) {
    const keyToken = extractKeyTokenFromEvent(e);
    if (keyToken && /^Digit[1-9]$/.test(keyToken)) {
      return { type: "selectTab", index: Number(keyToken.slice(5)) - 1 };
    }
  }

  return null;
}

export function findConflictingAction(
  actionId: ShortcutActionId,
  chord: string,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): ShortcutDefinition | null {
  for (const def of SHORTCUT_DEFINITIONS) {
    if (def.id === actionId) continue;
    const effective = getEffectiveChord(def.id, overrides, isMac);
    if (effective === chord) return def;
  }
  return null;
}

const MAC_KEY_LABELS: Record<string, string> = {
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
  Equal: "+",
  Minus: "−",
  BracketLeft: "[",
  BracketRight: "]",
  Slash: "/",
  Backslash: "\\",
  Backquote: "`",
  Comma: ",",
  Period: ".",
  Semicolon: ";",
  Quote: "'",
  Space: "Space",
  Tab: "⇥",
  Enter: "↩",
  Backspace: "⌫",
  Delete: "⌦",
  PageUp: "PgUp",
  PageDown: "PgDn",
  Home: "Home",
  End: "End",
};

const OTHER_KEY_LABELS: Record<string, string> = {
  ...MAC_KEY_LABELS,
  Minus: "-",
  Tab: "Tab",
  Enter: "Enter",
  Backspace: "Backspace",
  Delete: "Del",
};

function formatKeyToken(token: string, isMac: boolean): string {
  if (/^Digit[0-9]$/.test(token)) return token.slice(5);
  const table = isMac ? MAC_KEY_LABELS : OTHER_KEY_LABELS;
  return table[token] ?? token;
}

export function formatChordTokens(
  chord: string | null,
  isMac = IS_MAC,
): string[] {
  if (!chord) return [];
  const parsed = parseChord(chord);
  if (!parsed) return [];

  const tokens: string[] = [];
  if (isMac) {
    if (parsed.ctrl) tokens.push("⌃");
    if (parsed.alt) tokens.push("⌥");
    if (parsed.shift) tokens.push("⇧");
    if (parsed.meta) tokens.push("⌘");
  } else {
    if (parsed.ctrl) tokens.push("Ctrl");
    if (parsed.alt) tokens.push("Alt");
    if (parsed.shift) tokens.push("Shift");
    if (parsed.meta) tokens.push("Super");
  }
  tokens.push(formatKeyToken(parsed.key, isMac));
  return tokens;
}

export function formatChord(
  chord: string | null,
  isMac = IS_MAC,
): string | null {
  const tokens = formatChordTokens(chord, isMac);
  if (tokens.length === 0) return null;
  return isMac ? tokens.join("") : tokens.join("+");
}

export function formatShortcut(
  actionId: ShortcutActionId,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): string | null {
  return formatChord(getEffectiveChord(actionId, overrides, isMac), isMac);
}

export function formatShortcutTokens(
  actionId: ShortcutActionId,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): string[] {
  return formatChordTokens(getEffectiveChord(actionId, overrides, isMac), isMac);
}

export function formatTooltip(
  label: string,
  actionId: ShortcutActionId,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): string {
  const formatted = formatShortcut(actionId, overrides, isMac);
  return formatted ? `${label} (${formatted})` : label;
}

export function formatShortcutPair(
  prevId: ShortcutActionId,
  nextId: ShortcutActionId,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): string | null {
  const prevChord = getEffectiveChord(prevId, overrides, isMac);
  const nextChord = getEffectiveChord(nextId, overrides, isMac);
  const prevParsed = prevChord ? parseChord(prevChord) : null;
  const nextParsed = nextChord ? parseChord(nextChord) : null;

  if (
    prevParsed &&
    nextParsed &&
    prevParsed.ctrl === nextParsed.ctrl &&
    prevParsed.alt === nextParsed.alt &&
    prevParsed.shift === nextParsed.shift &&
    prevParsed.meta === nextParsed.meta
  ) {
    const prevTokens = formatChordTokens(prevChord, isMac);
    const prevMod = isMac
      ? prevTokens.slice(0, -1).join("")
      : `${prevTokens.slice(0, -1).join("+")}+`;
    const prevKey = formatKeyToken(prevParsed.key, isMac);
    const nextKey = formatKeyToken(nextParsed.key, isMac);
    return `${prevMod}${prevKey} / ${nextKey}`;
  }

  const prevLabel = formatChord(prevChord, isMac);
  const nextLabel = formatChord(nextChord, isMac);
  if (prevLabel && nextLabel) return `${prevLabel} / ${nextLabel}`;
  return prevLabel ?? nextLabel ?? null;
}

export function formatSelectTabRangeTokens(isMac = IS_MAC): string[] {
  return isMac ? ["⌘", "1–9"] : ["Alt", "1–9"];
}

export function getDangerousBindingWarning(
  chord: string,
  isMac = IS_MAC,
): string | null {
  const parsed = parseChord(chord);
  if (!parsed) return null;

  const isPlainCtrl = parsed.ctrl && !parsed.alt && !parsed.shift && !parsed.meta;
  const isPlainMeta = parsed.meta && !parsed.ctrl && !parsed.alt && !parsed.shift;

  if (isPlainCtrl) {
    if (parsed.key === "C") {
      return "Ctrl+C sends SIGINT in terminals and will interrupt running commands if intercepted.";
    }
    if (parsed.key === "D") {
      return "Ctrl+D sends EOF in terminals and exits interactive shells.";
    }
    if (parsed.key === "Z") {
      return "Ctrl+Z suspends foreground terminal processes.";
    }
    if (!isMac && ["W", "T", "B", "P", "O", "R", "L"].includes(parsed.key)) {
      return `Ctrl+${parsed.key} is commonly used by shells, tmux, or Vim inside the terminal.`;
    }
  }

  if (isMac && isPlainMeta) {
    if (parsed.key === "Q") {
      return "⌘Q is reserved by macOS to quit applications.";
    }
    if (parsed.key === "C" || parsed.key === "V" || parsed.key === "X") {
      return `⌘${parsed.key} is a standard macOS clipboard shortcut.`;
    }
    if (parsed.key === "K") {
      return "⌘K clears the active terminal buffer.";
    }
  }

  if (!isMac && parsed.ctrl && parsed.shift && !parsed.alt && !parsed.meta) {
    if (parsed.key === "C" || parsed.key === "V") {
      return `Ctrl+Shift+${parsed.key} is a standard terminal clipboard shortcut.`;
    }
  }

  if (!isMac && parsed.alt && !parsed.ctrl && !parsed.shift && !parsed.meta) {
    if (parsed.key === "F4") {
      return "Alt+F4 is reserved by the OS to close the window.";
    }
    if (/^Digit[1-9]$/.test(parsed.key)) {
      return `Alt+${parsed.key.slice(5)} is already used to switch directly to tab ${parsed.key.slice(5)}.`;
    }
  }

  if (isMac && isPlainMeta && /^Digit[1-9]$/.test(parsed.key)) {
    return `⌘${parsed.key.slice(5)} is already used to switch directly to tab ${parsed.key.slice(5)}.`;
  }

  return null;
}

export function resolveShortcutHint(
  target: ShortcutHintTarget,
  overrides?: KeybindingsMap,
  isMac = IS_MAC,
): { label: string; keys: string } | null {
  if (target === "worktreeNav") {
    const keys = formatShortcutPair("prevWorktree", "nextWorktree", overrides, isMac);
    return keys ? { label: "Switch Worktree", keys } : null;
  }
  if (target === "projectNav") {
    const keys = formatShortcutPair("prevProject", "nextProject", overrides, isMac);
    return keys ? { label: "Switch Project", keys } : null;
  }
  const keys = formatShortcut(target, overrides, isMac);
  if (!keys) return null;
  return { label: DEFINITION_BY_ID[target].label, keys };
}
