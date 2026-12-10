import { memo, useCallback, useEffect, useRef, useState } from "react";
import { Check, ChevronRight, FolderOpen, ListFilter } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../store/useAppStore";

export const PROJECT_FILTER_BUTTON_ID = "project-filter-button";

/**
 * Filter icon -> "Projetos" -> checklist of registered projects. Checked projects
 * limit what the sidebar lists; with none checked (the default) every project shows.
 */
export const ProjectFilterMenu = memo(function ProjectFilterMenu() {
  const { projects, selectedIds } = useAppStore(
    useShallow((s) => ({
      projects: s.projects,
      selectedIds: s.projectFilterIds,
    })),
  );
  const { toggleProjectFilter, clearProjectFilter } = useAppStore.getState();

  const [open, setOpen] = useState(false);
  const [projectsOpen, setProjectsOpen] = useState(false);
  const [focusFirstItem, setFocusFirstItem] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const firstItemRef = useRef<HTMLButtonElement>(null);
  const returnFocusRef = useRef<HTMLElement | null>(null);

  // Every close path returns focus to where it was (usually the terminal).
  const close = useCallback(() => {
    setOpen(false);
    setProjectsOpen(false);
    const previous = returnFocusRef.current;
    returnFocusRef.current = null;
    if (previous?.isConnected) previous.focus();
  }, []);

  useEffect(() => {
    if (!open) return;

    const onPointerDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) close();
    };
    // Capture phase so Escape closes the menu instead of reaching the terminal.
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

  useEffect(() => {
    if (!focusFirstItem || !projectsOpen) return;
    firstItemRef.current?.focus();
    setFocusFirstItem(false);
  }, [focusFirstItem, projectsOpen]);

  const selectedCount = selectedIds.length;

  return (
    <div ref={rootRef} className="relative">
      <button
        id={PROJECT_FILTER_BUTTON_ID}
        type="button"
        onClick={(e) => {
          if (open) {
            close();
            return;
          }
          // detail 0 = keyboard or programmatic click (⌘P): open straight to the list.
          const viaKeyboard = e.detail === 0;
          returnFocusRef.current =
            document.activeElement instanceof HTMLElement
              ? document.activeElement
              : null;
          setOpen(true);
          setProjectsOpen(viaKeyboard);
          setFocusFirstItem(viaKeyboard);
        }}
        title="Filtrar projetos (⌘P)"
        aria-haspopup="menu"
        aria-expanded={open}
        className={`flex h-5 items-center gap-1 rounded px-1 transition hover:bg-surface-hover ${
          selectedCount > 0 ? "text-accent-text" : "text-fg-muted hover:text-fg"
        }`}
      >
        <ListFilter className="h-3 w-3" />
        {selectedCount > 0 && (
          <span className="font-mono text-[10px] leading-none">
            {selectedCount}
          </span>
        )}
      </button>

      {open && (
        <div
          role="menu"
          className="absolute right-0 top-full z-50 mt-1 w-40 rounded-md border border-line bg-surface py-1 text-xs shadow-lg"
        >
          <div
            className="relative"
            onMouseEnter={() => setProjectsOpen(true)}
          >
            <button
              type="button"
              role="menuitem"
              aria-haspopup="menu"
              aria-expanded={projectsOpen}
              onClick={() => setProjectsOpen((v) => !v)}
              className={`flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-fg transition hover:bg-surface-hover ${
                projectsOpen ? "bg-surface-hover" : ""
              }`}
            >
              <span className="flex-1">Projetos</span>
              {selectedCount > 0 && (
                <span className="font-mono text-[10px] text-accent-text">
                  {selectedCount}
                </span>
              )}
              <ChevronRight className="h-3 w-3 text-fg-muted" />
            </button>

            {projectsOpen && (
              <div
                role="menu"
                className="absolute left-full top-0 ml-1 w-56 rounded-md border border-line bg-surface py-1 shadow-lg"
              >
                {projects.length === 0 ? (
                  <div className="px-2.5 py-2 text-fg-muted">
                    Nenhum projeto cadastrado.
                  </div>
                ) : (
                  <div className="max-h-80 overflow-y-auto">
                    {projects.map((project, index) => {
                      const checked = selectedIds.includes(project.id);
                      return (
                        <button
                          key={project.id}
                          ref={index === 0 ? firstItemRef : undefined}
                          type="button"
                          role="menuitemcheckbox"
                          aria-checked={checked}
                          onClick={() => toggleProjectFilter(project.id)}
                          title={project.path}
                          className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-fg transition hover:bg-surface-hover focus:bg-surface-hover focus:outline-none"
                        >
                          <span
                            className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-sm border ${
                              checked
                                ? "border-accent-ring bg-accent-soft text-accent-text"
                                : "border-line"
                            }`}
                          >
                            {checked && <Check className="h-2.5 w-2.5" />}
                          </span>
                          {project.emoji ? (
                            <span className="w-3.5 shrink-0 text-center text-[12px] leading-none">
                              {project.emoji}
                            </span>
                          ) : (
                            <FolderOpen className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
                          )}
                          <span className="min-w-0 flex-1 truncate">
                            {project.name}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}

                <div className="mt-1 border-t border-line-subtle px-2.5 pt-1.5 pb-1">
                  {selectedCount > 0 ? (
                    <button
                      type="button"
                      onClick={clearProjectFilter}
                      className="text-[11px] text-accent-text hover:underline"
                    >
                      Mostrar todos
                    </button>
                  ) : (
                    <span className="text-[10px] text-fg-muted">
                      Nenhum marcado: todos aparecem.
                    </span>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
});
