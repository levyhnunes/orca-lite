import { memo, useState } from "react";
import { GitBranch, Plus, Terminal, X } from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { TerminalTab } from "../types";

interface TabBarProps {
  workspaceName: string;
  workspaceEmoji: string | null;
  workspacePath: string;
  branchName: string | null;
  tabs: TerminalTab[];
  activeTabId: string | null;
}

export const TabBar = memo(function TabBar({
  workspaceName,
  workspaceEmoji,
  workspacePath,
  branchName,
  tabs,
  activeTabId,
}: TabBarProps) {
  const [editingTabId, setEditingTabId] = useState<string | null>(null);
  const [draftTitle, setDraftTitle] = useState("");

  const { setActiveTab, createTab, closeTab, renameTab } =
    useAppStore.getState();

  const startEditing = (tab: TerminalTab) => {
    setEditingTabId(tab.id);
    setDraftTitle(tab.title);
  };

  const commitEditing = () => {
    if (editingTabId && draftTitle.trim()) {
      renameTab(workspacePath, editingTabId, draftTitle.trim());
    }
    setEditingTabId(null);
    setDraftTitle("");
  };

  return (
    <header
      data-tauri-drag-region
      className="flex h-11 shrink-0 select-none items-center justify-between gap-2 border-b border-line-subtle bg-header px-2"
    >
      <div className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
        {tabs.map((tab) => {
          const isActive = tab.id === activeTabId;
          const isEditing = editingTabId === tab.id;

          return (
            <div
              key={tab.id}
              onClick={() => setActiveTab(workspacePath, tab.id)}
              onDoubleClick={() => startEditing(tab)}
              className={`group flex h-8 max-w-[200px] shrink-0 cursor-pointer items-center gap-2 rounded-md border px-2.5 text-xs transition ${
                isActive
                  ? "border-line bg-surface-active text-fg shadow-sm"
                  : "border-transparent bg-transparent text-fg-muted hover:bg-surface-hover hover:text-fg"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                  tab.status === "running" ? "bg-emerald-500" : "bg-fg-muted"
                }`}
              />
              <Terminal className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
              {isEditing ? (
                <input
                  autoFocus
                  value={draftTitle}
                  onChange={(e) => setDraftTitle(e.target.value)}
                  onBlur={commitEditing}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") commitEditing();
                    if (e.key === "Escape") setEditingTabId(null);
                  }}
                  onClick={(e) => e.stopPropagation()}
                  className="w-24 rounded bg-input px-1 py-0.5 text-xs text-fg outline-none ring-1 ring-accent-ring"
                />
              ) : (
                <span
                  className="truncate font-medium"
                  title="Clique duplo para renomear"
                >
                  {tab.title}
                </span>
              )}
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  closeTab(workspacePath, tab.id);
                }}
                title="Fechar aba (⌘W)"
                className={`ml-0.5 rounded p-0.5 text-fg-muted transition hover:bg-surface-hover hover:text-fg ${
                  isActive ? "opacity-80" : "opacity-0 group-hover:opacity-100"
                }`}
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          );
        })}

        <button
          type="button"
          onClick={() => createTab(workspacePath)}
          title="Nova aba de terminal (⌘T)"
          className="ml-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
        >
          <Plus className="h-4 w-4" />
        </button>
      </div>

      <div
        data-tauri-drag-region
        className="hidden shrink-0 items-center gap-2 pr-2 text-xs text-fg-muted sm:flex"
        title={workspacePath}
      >
        <span className="flex max-w-[180px] items-center gap-1.5 font-medium text-fg-secondary">
          {workspaceEmoji && (
            <span className="shrink-0 text-sm leading-none">
              {workspaceEmoji}
            </span>
          )}
          <span className="truncate">{workspaceName}</span>
        </span>
        {branchName && (
          <span className="inline-flex max-w-[160px] items-center gap-1 rounded-md border border-line bg-badge px-2 py-0.5 font-mono text-[11px] text-accent-text">
            <GitBranch className="h-3 w-3 shrink-0" />
            <span className="truncate">{branchName}</span>
          </span>
        )}
      </div>
    </header>
  );
});
