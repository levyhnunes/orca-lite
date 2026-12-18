import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, FolderOpen, FolderPlus, Search, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { formatShortcut, formatTooltip } from "../lib/shortcuts";
import { useAppStore } from "../store/useAppStore";

export const PROJECT_FILTER_BUTTON_ID = "project-filter-button";

interface ProjectFilterMenuProps {
  workspaceName: string | null;
  workspaceEmoji: string | null;
  branchName: string | null;
  onAddProject: () => void;
}

/**
 * VS Code Command Center pill in the Title Bar.
 * Opens a Quick Pick checklist to filter which projects appear in the Explorer sidebar.
 */
export const ProjectFilterMenu = memo(function ProjectFilterMenu({
  workspaceName,
  workspaceEmoji,
  branchName,
  onAddProject,
}: ProjectFilterMenuProps) {
  const { projects, selectedIds, keybindings } = useAppStore(
    useShallow((s) => ({
      projects: s.projects,
      selectedIds: s.projectFilterIds,
      keybindings: s.keybindings,
    })),
  );
  const filterShortcutLabel = formatShortcut("openProjectFilter", keybindings);
  const { toggleProjectFilter, clearProjectFilter } = useAppStore.getState();

  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const returnFocusRef = useRef<HTMLElement | null>(null);

  const close = useCallback(() => {
    setOpen(false);
    setQuery("");
    const previous = returnFocusRef.current;
    returnFocusRef.current = null;
    if (previous?.isConnected) previous.focus();
  }, []);

  useEffect(() => {
    if (!open) return;

    inputRef.current?.focus();

    const onPointerDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) close();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close();
    };

    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, close]);

  const filteredProjects = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return projects;
    return projects.filter(
      (p) =>
        p.name.toLowerCase().includes(q) || p.path.toLowerCase().includes(q),
    );
  }, [projects, query]);

  const selectedCount = selectedIds.length;

  return (
    <div ref={rootRef} className="relative flex w-full max-w-[440px] justify-center">
      <button
        id={PROJECT_FILTER_BUTTON_ID}
        type="button"
        onClick={(e) => {
          if (open) {
            close();
            return;
          }
          if (e.nativeEvent.isTrusted) {
            useAppStore.getState().showShortcutHint("openProjectFilter");
          }
          returnFocusRef.current =
            document.activeElement instanceof HTMLElement
              ? document.activeElement
              : null;
          setOpen(true);
        }}
        title={formatTooltip(
          "Filter projects in Explorer",
          "openProjectFilter",
          keybindings,
        )}
        aria-haspopup="menu"
        aria-expanded={open}
        className={`flex h-[24px] w-full items-center justify-center gap-1.5 rounded-[5px] border px-2.5 text-[12px] transition ${
          open
            ? "border-accent bg-surface text-fg"
            : "border-line bg-input/70 text-fg-secondary hover:border-line-strong hover:bg-surface-hover hover:text-fg"
        }`}
      >
        <Search className="h-3 w-3 shrink-0 text-fg-muted" />
        <span className="flex min-w-0 items-center gap-1.5 truncate">
          {workspaceName ? (
            <>
              {workspaceEmoji && (
                <span className="shrink-0 text-[12px] leading-none">
                  {workspaceEmoji}
                </span>
              )}
              <span className="truncate font-medium text-fg">
                {workspaceName}
              </span>
              {branchName && (
                <span className="hidden truncate font-mono text-[11px] text-fg-muted sm:inline">
                  — {branchName}
                </span>
              )}
            </>
          ) : (
            <span className="truncate text-fg-muted">Orca Lite</span>
          )}
        </span>

        {selectedCount > 0 ? (
          <span className="ml-1 shrink-0 rounded-[3px] bg-accent px-1.5 py-px font-mono text-[10.5px] font-medium leading-none text-accent-fg">
            {selectedCount}
          </span>
        ) : (
          filterShortcutLabel && (
            <kbd className="ml-1 hidden shrink-0 rounded-[3px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[11.5px] font-medium leading-none tracking-[0.03em] text-fg-secondary sm:inline">
              {filterShortcutLabel}
            </kbd>
          )
        )}
      </button>

      {open && (
        <div
          role="menu"
          className="fixed left-1/2 top-[38px] z-50 w-[460px] max-w-[calc(100vw-24px)] -translate-x-1/2 overflow-hidden rounded-[6px] border border-line bg-surface shadow-2xl"
        >
          <div className="flex items-center gap-2 border-b border-line-subtle px-2.5 py-2">
            <Search className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
            <input
              ref={inputRef}
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter Explorer projects by name or path..."
              className="min-w-0 flex-1 bg-transparent text-[12px] text-fg outline-none placeholder:text-fg-muted"
            />
            {query && (
              <button
                type="button"
                onClick={() => setQuery("")}
                className="rounded-[3px] p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>

          <div className="max-h-72 overflow-y-auto py-1">
            {projects.length === 0 ? (
              <div className="px-3 py-4 text-center text-[12px] text-fg-muted">
                No projects added yet.
              </div>
            ) : filteredProjects.length === 0 ? (
              <div className="px-3 py-4 text-center text-[12px] text-fg-muted">
                No matching projects.
              </div>
            ) : (
              filteredProjects.map((project) => {
                const checked = selectedIds.includes(project.id);
                return (
                  <button
                    key={project.id}
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={checked}
                    onClick={() => toggleProjectFilter(project.id)}
                    title={project.path}
                    className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[12px] text-fg transition hover:bg-list-active hover:text-list-active-fg focus:bg-list-active focus:text-list-active-fg focus:outline-none"
                  >
                    <span
                      className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-[2px] border ${
                        checked
                          ? "border-accent bg-accent text-accent-fg"
                          : "border-line-strong bg-input"
                      }`}
                    >
                      {checked && <Check className="h-2.5 w-2.5" />}
                    </span>
                    {project.emoji ? (
                      <span className="w-4 shrink-0 text-center text-[12px] leading-none">
                        {project.emoji}
                      </span>
                    ) : (
                      <FolderOpen className="h-3.5 w-3.5 shrink-0 text-accent-icon" />
                    )}
                    <span className="shrink-0 font-medium">{project.name}</span>
                    <span className="min-w-0 flex-1 truncate font-mono text-[10.5px] opacity-65">
                      {project.path}
                    </span>
                  </button>
                );
              })
            )}
          </div>

          <div className="flex items-center justify-between border-t border-line-subtle bg-header/80 px-3 py-1.5 text-[11px] text-fg-muted">
            {selectedCount > 0 ? (
              <button
                type="button"
                onClick={clearProjectFilter}
                className="text-accent-text hover:underline"
              >
                Clear filter ({selectedCount} selected)
              </button>
            ) : (
              <span>Unchecked = show all projects in Explorer</span>
            )}
            <button
              type="button"
              onClick={() => {
                close();
                useAppStore.getState().showShortcutHint("addProject");
                onAddProject();
              }}
              className="inline-flex items-center gap-1 text-fg-secondary hover:text-fg"
            >
              <FolderPlus className="h-3 w-3" />
              <span>Open Folder</span>
            </button>
          </div>
        </div>
      )}
    </div>
  );
});
