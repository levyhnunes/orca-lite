import type { ITheme } from "@xterm/xterm";
import type { ThemeId } from "../types";

export interface AppTheme {
  id: ThemeId;
  name: string;
  description: string;
  terminal: ITheme;
}

export const DEFAULT_THEME_ID: ThemeId = "midnight";
const TERMINAL_NATIVE_DEFAULT_THEME: ITheme = {};
const THEME_STORAGE_KEY = "orca-lite.theme";
const TERMINAL_DEFAULT_STORAGE_KEY = "orca-lite.terminalDefaultTheme";

export const THEMES: readonly AppTheme[] = [
  {
    id: "midnight",
    name: "Midnight",
    description: "Azul escuro padrão",
    terminal: {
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
    },
  },
  {
    id: "obsidian",
    name: "Obsidian",
    description: "Preto OLED com violeta",
    terminal: {
      background: "#08080a",
      foreground: "#f1f1f5",
      cursor: "#a78bfa",
      cursorAccent: "#08080a",
      selectionBackground: "rgba(167, 139, 250, 0.28)",
      selectionInactiveBackground: "rgba(161, 161, 170, 0.18)",
      black: "#18181b",
      red: "#fb7185",
      green: "#34d399",
      yellow: "#fbbf24",
      blue: "#818cf8",
      magenta: "#c084fc",
      cyan: "#2dd4bf",
      white: "#e4e4e7",
      brightBlack: "#71717a",
      brightRed: "#fda4af",
      brightGreen: "#6ee7b7",
      brightYellow: "#fcd34d",
      brightBlue: "#a5b4fc",
      brightMagenta: "#d8b4fe",
      brightCyan: "#5eead4",
      brightWhite: "#ffffff",
    },
  },
  {
    id: "nordic",
    name: "Nordic",
    description: "Ardósia ártica suave",
    terminal: {
      background: "#1e2430",
      foreground: "#e5e9f0",
      cursor: "#88c0d0",
      cursorAccent: "#1e2430",
      selectionBackground: "rgba(136, 192, 208, 0.28)",
      selectionInactiveBackground: "rgba(129, 161, 193, 0.18)",
      black: "#2e3440",
      red: "#bf616a",
      green: "#a3be8c",
      yellow: "#ebcb8b",
      blue: "#81a1c1",
      magenta: "#b48ead",
      cyan: "#88c0d0",
      white: "#e5e9f0",
      brightBlack: "#616e88",
      brightRed: "#d08770",
      brightGreen: "#b5cfa0",
      brightYellow: "#f0d8a8",
      brightBlue: "#9bb8d6",
      brightMagenta: "#c8a7c1",
      brightCyan: "#8fbcbb",
      brightWhite: "#eceff4",
    },
  },
  {
    id: "paper",
    name: "Paper",
    description: "Claro de alto contraste",
    terminal: {
      background: "#ffffff",
      foreground: "#1e293b",
      cursor: "#0284c7",
      cursorAccent: "#ffffff",
      selectionBackground: "rgba(2, 132, 199, 0.2)",
      selectionInactiveBackground: "rgba(100, 116, 139, 0.16)",
      black: "#0f172a",
      red: "#dc2626",
      green: "#15803d",
      yellow: "#a16207",
      blue: "#1d4ed8",
      magenta: "#7e22ce",
      cyan: "#0e7490",
      white: "#cbd5e1",
      brightBlack: "#64748b",
      brightRed: "#ef4444",
      brightGreen: "#16a34a",
      brightYellow: "#ca8a04",
      brightBlue: "#2563eb",
      brightMagenta: "#9333ea",
      brightCyan: "#0891b2",
      brightWhite: "#f8fafc",
    },
  },
];

const THEME_BY_ID = Object.fromEntries(
  THEMES.map((theme) => [theme.id, theme]),
) as Record<ThemeId, AppTheme>;

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && Object.hasOwn(THEME_BY_ID, value);
}

export function resolveTerminalTheme(
  id: ThemeId,
  useDefault: boolean,
): ITheme {
  if (useDefault) return TERMINAL_NATIVE_DEFAULT_THEME;
  return (THEME_BY_ID[id] ?? THEME_BY_ID[DEFAULT_THEME_ID]).terminal;
}

function readCachedThemePrefs(): {
  theme: ThemeId;
  terminalDefaultTheme: boolean;
} {
  try {
    const rawTheme = window.localStorage.getItem(THEME_STORAGE_KEY);
    const rawTerminalDefault = window.localStorage.getItem(
      TERMINAL_DEFAULT_STORAGE_KEY,
    );
    return {
      theme: isThemeId(rawTheme) ? rawTheme : DEFAULT_THEME_ID,
      terminalDefaultTheme: rawTerminalDefault === "1",
    };
  } catch {
    return {
      theme: DEFAULT_THEME_ID,
      terminalDefaultTheme: false,
    };
  }
}

export const INITIAL_THEME_PREFS = readCachedThemePrefs();

export function applyDocumentTheme(
  id: ThemeId,
  terminalDefaultTheme: boolean,
): void {
  const root = document.documentElement;
  if (root.dataset.theme !== id) {
    root.dataset.theme = id;
  }
  if (terminalDefaultTheme) {
    if (root.dataset.terminalTheme !== "native") {
      root.dataset.terminalTheme = "native";
    }
  } else if (root.dataset.terminalTheme !== undefined) {
    delete root.dataset.terminalTheme;
  }
}

export function cacheThemePrefs(
  id: ThemeId,
  terminalDefaultTheme: boolean,
): void {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, id);
    window.localStorage.setItem(
      TERMINAL_DEFAULT_STORAGE_KEY,
      terminalDefaultTheme ? "1" : "0",
    );
  } catch {
    // Ignore storage access failures.
  }
}
