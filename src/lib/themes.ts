import type { ITheme } from "@xterm/xterm";
import type { ThemeId } from "../types";

export interface AppTheme {
  id: ThemeId;
  name: string;
  description: string;
  terminal: ITheme;
}

export const DEFAULT_THEME_ID: ThemeId = "vscode-dark";
const TERMINAL_NATIVE_DEFAULT_THEME: ITheme = {};
const THEME_STORAGE_KEY = "orca-lite.theme";
const TERMINAL_DEFAULT_STORAGE_KEY = "orca-lite.terminalDefaultTheme";

export const THEMES: readonly AppTheme[] = [
  {
    id: "vscode-dark",
    name: "Dark Modern",
    description: "VS Code Dark Modern",
    terminal: {
      background: "#1f1f1f",
      foreground: "#cccccc",
      cursor: "#aeafad",
      cursorAccent: "#1f1f1f",
      selectionBackground: "#264f78",
      selectionInactiveBackground: "#3a3d41",
      black: "#000000",
      red: "#cd3131",
      green: "#0dbc79",
      yellow: "#e5e510",
      blue: "#2472c8",
      magenta: "#bc3fbc",
      cyan: "#11a8cd",
      white: "#e5e5e5",
      brightBlack: "#666666",
      brightRed: "#f14c4c",
      brightGreen: "#23d18b",
      brightYellow: "#f5f543",
      brightBlue: "#3b8eea",
      brightMagenta: "#d670d6",
      brightCyan: "#29b8db",
      brightWhite: "#e5e5e5",
    },
  },
  {
    id: "vscode-light",
    name: "Light Modern",
    description: "VS Code Light Modern",
    terminal: {
      background: "#ffffff",
      foreground: "#333333",
      cursor: "#333333",
      cursorAccent: "#ffffff",
      selectionBackground: "#add6ff",
      selectionInactiveBackground: "#e5ebf1",
      black: "#000000",
      red: "#cd3131",
      green: "#107c10",
      yellow: "#949800",
      blue: "#0451a5",
      magenta: "#bc05bc",
      cyan: "#0598bc",
      white: "#555555",
      brightBlack: "#666666",
      brightRed: "#cd3131",
      brightGreen: "#14ce14",
      brightYellow: "#b5ba00",
      brightBlue: "#0451a5",
      brightMagenta: "#bc05bc",
      brightCyan: "#0598bc",
      brightWhite: "#a5a5a5",
    },
  },
  {
    id: "graphite",
    name: "Graphite",
    description: "Flat charcoal with steel blue",
    terminal: {
      background: "#1a1a1a",
      foreground: "#d6d6d6",
      cursor: "#7daad4",
      cursorAccent: "#1a1a1a",
      selectionBackground: "rgba(125, 170, 212, 0.28)",
      selectionInactiveBackground: "rgba(160, 160, 160, 0.18)",
      black: "#262626",
      red: "#e06c6c",
      green: "#6cc28e",
      yellow: "#d9b86c",
      blue: "#7daad4",
      magenta: "#b89ad6",
      cyan: "#68aac4",
      white: "#c0c0c0",
      brightBlack: "#6b6b6b",
      brightRed: "#f08585",
      brightGreen: "#86d6a4",
      brightYellow: "#ecc981",
      brightBlue: "#97c0e6",
      brightMagenta: "#cbb1e6",
      brightCyan: "#84c2d8",
      brightWhite: "#f2f2f2",
    },
  },
  {
    id: "one-dark",
    name: "One Dark",
    description: "Atom's balanced classic",
    terminal: {
      background: "#282c34",
      foreground: "#abb2bf",
      cursor: "#528bff",
      cursorAccent: "#282c34",
      selectionBackground: "rgba(171, 178, 191, 0.19)",
      selectionInactiveBackground: "rgba(171, 178, 191, 0.12)",
      black: "#3f4451",
      red: "#e05561",
      green: "#8cc265",
      yellow: "#d18f52",
      blue: "#4aa5f0",
      magenta: "#c162de",
      cyan: "#42b3c2",
      white: "#d7dae0",
      brightBlack: "#4f5666",
      brightRed: "#ff616e",
      brightGreen: "#a5e075",
      brightYellow: "#f0a45d",
      brightBlue: "#4dc4ff",
      brightMagenta: "#de73ff",
      brightCyan: "#4cd1e0",
      brightWhite: "#e6e6e6",
    },
  },
  {
    id: "tokyo-night",
    name: "Tokyo Night",
    description: "Deep indigo with soft neon",
    terminal: {
      background: "#1a1b26",
      foreground: "#c0caf5",
      cursor: "#c0caf5",
      cursorAccent: "#1a1b26",
      selectionBackground: "#283457",
      selectionInactiveBackground: "rgba(81, 92, 126, 0.3)",
      black: "#15161e",
      red: "#f7768e",
      green: "#9ece6a",
      yellow: "#e0af68",
      blue: "#7aa2f7",
      magenta: "#bb9af7",
      cyan: "#7dcfff",
      white: "#a9b1d6",
      brightBlack: "#414868",
      brightRed: "#ff899d",
      brightGreen: "#9fe044",
      brightYellow: "#faba4a",
      brightBlue: "#8db0ff",
      brightMagenta: "#c7a9ff",
      brightCyan: "#a4daff",
      brightWhite: "#c0caf5",
    },
  },
  {
    id: "catppuccin-mocha",
    name: "Catppuccin Mocha",
    description: "Soothing warm pastels",
    terminal: {
      background: "#1e1e2e",
      foreground: "#cdd6f4",
      cursor: "#f5e0dc",
      cursorAccent: "#11111b",
      selectionBackground: "#353749",
      selectionInactiveBackground: "rgba(88, 91, 112, 0.3)",
      black: "#45475a",
      red: "#f38ba8",
      green: "#a6e3a1",
      yellow: "#f9e2af",
      blue: "#89b4fa",
      magenta: "#f5c2e7",
      cyan: "#94e2d5",
      white: "#a6adc8",
      brightBlack: "#585b70",
      brightRed: "#f37799",
      brightGreen: "#89d88b",
      brightYellow: "#ebd391",
      brightBlue: "#74a8fc",
      brightMagenta: "#f2aede",
      brightCyan: "#6bd7ca",
      brightWhite: "#bac2de",
    },
  },
  {
    id: "ayu-dark",
    name: "Ayu Dark",
    description: "The original: near-black with warm amber",
    terminal: {
      background: "#0b0e14",
      foreground: "#bfbdb6",
      cursor: "#e6b450",
      cursorAccent: "#0b0e14",
      selectionBackground: "rgba(64, 159, 255, 0.3)",
      selectionInactiveBackground: "rgba(64, 159, 255, 0.15)",
      black: "#11151c",
      red: "#f07178",
      green: "#aad94c",
      yellow: "#ffb454",
      blue: "#59c2ff",
      magenta: "#d2a6ff",
      cyan: "#95e6cb",
      white: "#bfbdb6",
      brightBlack: "#565b66",
      brightRed: "#f26d78",
      brightGreen: "#7fd962",
      brightYellow: "#e6b450",
      brightBlue: "#73b8ff",
      brightMagenta: "#dfbfff",
      brightCyan: "#39bae6",
      brightWhite: "#e6e1cf",
    },
  },
  {
    id: "ayu-mirage",
    name: "Ayu Mirage",
    description: "Muted blue-gray with soft gold",
    terminal: {
      background: "#242936",
      foreground: "#cccac2",
      cursor: "#ffcc66",
      cursorAccent: "#242936",
      selectionBackground: "rgba(64, 159, 255, 0.25)",
      selectionInactiveBackground: "rgba(64, 159, 255, 0.13)",
      black: "#171b24",
      red: "#f28779",
      green: "#d5ff80",
      yellow: "#ffd173",
      blue: "#73d0ff",
      magenta: "#dfbfff",
      cyan: "#95e6cb",
      white: "#cccac2",
      brightBlack: "#707a8c",
      brightRed: "#f27983",
      brightGreen: "#87d96c",
      brightYellow: "#ffcc66",
      brightBlue: "#80bfff",
      brightMagenta: "#e6ccff",
      brightCyan: "#5ccfe6",
      brightWhite: "#f3f4f5",
    },
  },
  {
    id: "ayu-light",
    name: "Ayu Light",
    description: "Bright and clean with orange accents",
    terminal: {
      background: "#fcfcfc",
      foreground: "#5c6166",
      cursor: "#f29718",
      cursorAccent: "#fcfcfc",
      selectionBackground: "rgba(3, 91, 214, 0.16)",
      selectionInactiveBackground: "rgba(3, 91, 214, 0.08)",
      black: "#5c6166",
      red: "#e65050",
      green: "#6cbf43",
      yellow: "#eba400",
      blue: "#399ee6",
      magenta: "#a37acc",
      cyan: "#4cbf99",
      white: "#c9ced3",
      brightBlack: "#8a9199",
      brightRed: "#f07171",
      brightGreen: "#86b300",
      brightYellow: "#f2ae49",
      brightBlue: "#55b4d4",
      brightMagenta: "#b78fe0",
      brightCyan: "#3cad8a",
      brightWhite: "#f3f4f5",
    },
  },
  {
    id: "midnight",
    name: "Midnight",
    description: "Deep slate blue",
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
    description: "OLED black with violet",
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
    description: "Soft arctic slate",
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
    description: "High-contrast light",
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

export function getThemeById(id: ThemeId): AppTheme {
  return THEME_BY_ID[id] ?? THEME_BY_ID[DEFAULT_THEME_ID];
}

export function resolveTerminalTheme(
  id: ThemeId,
  useDefault: boolean,
): ITheme {
  if (useDefault) return TERMINAL_NATIVE_DEFAULT_THEME;
  return getThemeById(id).terminal;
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
