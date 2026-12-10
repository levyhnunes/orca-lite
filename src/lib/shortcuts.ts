export type GlobalShortcut =
  | { type: "addProject" }
  | { type: "openProjectFilter" }
  | { type: "newTab" }
  | { type: "closeTab" }
  | { type: "prevTab" }
  | { type: "nextTab" }
  | { type: "selectTab"; index: number };

export function matchGlobalShortcut(e: KeyboardEvent): GlobalShortcut | null {
  if (!e.metaKey || e.ctrlKey || e.altKey) return null;

  const key = e.key.toLowerCase();

  if (e.shiftKey) {
    if (key === "[" || e.code === "BracketLeft") return { type: "prevTab" };
    if (key === "]" || e.code === "BracketRight") return { type: "nextTab" };
    return null;
  }

  if (key === "o") return { type: "addProject" };
  if (key === "p") return { type: "openProjectFilter" };
  if (key === "t") return { type: "newTab" };
  if (key === "w") return { type: "closeTab" };
  if (key >= "1" && key <= "9") {
    return { type: "selectTab", index: Number(key) - 1 };
  }

  return null;
}
