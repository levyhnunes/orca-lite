export type GlobalShortcut =
  | { type: "addProject" }
  | { type: "openProjectFilter" }
  | { type: "toggleSidebar" }
  | { type: "toggleGitPanel" }
  | { type: "newTab" }
  | { type: "closeTab" }
  | { type: "prevTab" }
  | { type: "nextTab" }
  | { type: "selectTab"; index: number }
  | { type: "zoomIn" }
  | { type: "zoomOut" }
  | { type: "zoomReset" };

export function matchGlobalShortcut(e: KeyboardEvent): GlobalShortcut | null {
  if (!e.metaKey || e.ctrlKey || e.altKey) return null;

  const key = e.key.toLowerCase();

  // Cmd + / Cmd = / Cmd - / Cmd 0, matched by physical key so Shift and keyboard layout don't matter.
  if (e.code === "Equal" || e.code === "NumpadAdd" || key === "+" || key === "=") {
    return { type: "zoomIn" };
  }
  if (e.code === "Minus" || e.code === "NumpadSubtract" || key === "-") {
    return { type: "zoomOut" };
  }
  if (!e.shiftKey && (e.code === "Digit0" || e.code === "Numpad0")) {
    return { type: "zoomReset" };
  }

  if (e.shiftKey) {
    if (key === "[" || e.code === "BracketLeft") return { type: "prevTab" };
    if (key === "]" || e.code === "BracketRight") return { type: "nextTab" };
    if (key === "g") return { type: "toggleGitPanel" };
    return null;
  }

  if (key === "o") return { type: "addProject" };
  if (key === "p") return { type: "openProjectFilter" };
  if (key === "b") return { type: "toggleSidebar" };
  if (key === "t") return { type: "newTab" };
  if (key === "w") return { type: "closeTab" };
  if (key >= "1" && key <= "9") {
    return { type: "selectTab", index: Number(key) - 1 };
  }

  return null;
}
