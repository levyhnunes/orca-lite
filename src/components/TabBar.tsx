import { memo, useCallback, useEffect, useState } from "react";
import { GitBranch, PanelLeft, Plus, Terminal, X } from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { AgentStatus, TerminalTab } from "../types";
import { AgentStatusBadge } from "./AgentStatusBadge";

interface TabBarProps {
  workspaceName: string;
  workspaceEmoji: string | null;
  workspacePath: string;
  branchName: string | null;
  sidebarCollapsed: boolean;
  onToggleSidebar: () => void;
  gitPanelOpen: boolean;
  onToggleGitPanel: () => void;
  tabs: TerminalTab[];
  activeTabId: string | null;
}

const ACTIVE_TAB_BORDER: Record<AgentStatus, string> = {
  idle: "border-line",
  working: "border-accent-ring",
  waiting: "border-amber-500/60",
  done: "border-emerald-500/45",
};

const INACTIVE_TAB_TONE: Record<AgentStatus, string> = {
  idle: "border-transparent bg-transparent text-fg-muted hover:bg-surface-hover hover:text-fg",
  working:
    "border-accent-ring/60 bg-accent-soft/60 text-fg hover:bg-accent-soft",
  waiting:
    "border-amber-500/45 bg-amber-500/10 text-fg hover:bg-amber-500/15",
  done: "border-emerald-500/35 bg-emerald-500/10 text-fg hover:bg-emerald-500/15",
};

const AGENT_DOT_TONE: Partial<Record<AgentStatus, string>> = {
  waiting: "bg-amber-500",
  working: "bg-accent-icon",
};

interface TabItemProps {
  tab: TerminalTab;
  workspacePath: string;
  isActive: boolean;
  isEditing: boolean;
  onStartEditing: (tabId: string) => void;
  onCommitEditing: (tabId: string, title: string) => void;
  onCancelEditing: () => void;
}

const TabItem = memo(function TabItem({
  tab,
  workspacePath,
  isActive,
  isEditing,
  onStartEditing,
  onCommitEditing,
  onCancelEditing,
}: TabItemProps) {
  const [draftTitle, setDraftTitle] = useState(tab.title);
  const agentState = useAppStore((s) => s.agentStateByTabId[tab.id]);
  const agentStatus: AgentStatus = agentState?.status ?? "idle";
  const { setActiveTab, closeTab } = useAppStore.getState();

  useEffect(() => {
    if (isEditing) {
      setDraftTitle(tab.title);
    }
  }, [isEditing, tab.title]);

  const tabToneClass = isActive
    ? `${ACTIVE_TAB_BORDER[agentStatus]} bg-surface-active text-fg shadow-sm`
    : INACTIVE_TAB_TONE[agentStatus];

  const dotClass =
    AGENT_DOT_TONE[agentStatus] ??
    (tab.status === "running" ? "bg-emerald-500" : "bg-fg-muted");

  return (
    <div
      onClick={() => setActiveTab(workspacePath, tab.id)}
      onDoubleClick={() => onStartEditing(tab.id)}
      className={`group flex h-8 max-w-[260px] shrink-0 cursor-pointer items-center gap-2 rounded-md border px-2.5 text-xs transition ${tabToneClass}`}
    >
      <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${dotClass}`} />
      <Terminal className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
      {isEditing ? (
        <input
          autoFocus
          value={draftTitle}
          onChange={(e) => setDraftTitle(e.target.value)}
          onBlur={() => onCommitEditing(tab.id, draftTitle)}
          onKeyDown={(e) => {
            if (e.key === "Enter") onCommitEditing(tab.id, draftTitle);
            if (e.key === "Escape") onCancelEditing();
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
      {agentState && agentStatus !== "idle" && (
        <AgentStatusBadge
          variant="tab"
          status={agentStatus}
          reason={agentState.reason}
          agentName={agentState.agentName}
          message={agentState.message}
        />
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
});

export const TabBar = memo(function TabBar({
  workspaceName,
  workspaceEmoji,
  workspacePath,
  branchName,
  sidebarCollapsed,
  onToggleSidebar,
  gitPanelOpen,
  onToggleGitPanel,
  tabs,
  activeTabId,
}: TabBarProps) {
  const [editingTabId, setEditingTabId] = useState<string | null>(null);
  const { createTab, renameTab } = useAppStore.getState();

  const startEditing = useCallback((tabId: string) => {
    setEditingTabId(tabId);
  }, []);

  const commitEditing = useCallback(
    (tabId: string, title: string) => {
      const trimmed = title.trim();
      if (trimmed) {
        renameTab(workspacePath, tabId, trimmed);
      }
      setEditingTabId(null);
    },
    [renameTab, workspacePath],
  );

  const cancelEditing = useCallback(() => {
    setEditingTabId(null);
  }, []);

  return (
    <header
      data-tauri-drag-region
      className={`flex h-11 shrink-0 select-none items-center justify-between gap-2 border-b border-line-subtle bg-header pr-2 ${
        sidebarCollapsed ? "pl-[76px]" : "pl-2"
      }`}
    >
      <div className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
        {sidebarCollapsed && (
          <>
            <button
              type="button"
              onClick={onToggleSidebar}
              title="Mostrar sidebar (⌘B)"
              className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
            >
              <PanelLeft className="h-3.5 w-3.5" />
            </button>
            <span className="mx-1 h-4 w-px shrink-0 bg-line-subtle" />
          </>
        )}
        {tabs.map((tab) => (
          <TabItem
            key={tab.id}
            tab={tab}
            workspacePath={workspacePath}
            isActive={tab.id === activeTabId}
            isEditing={editingTabId === tab.id}
            onStartEditing={startEditing}
            onCommitEditing={commitEditing}
            onCancelEditing={cancelEditing}
          />
        ))}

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
        className="flex shrink-0 items-center gap-2 pr-2 text-xs text-fg-muted"
        title={workspacePath}
      >
        <span className="hidden max-w-[180px] items-center gap-1.5 font-medium text-fg-secondary md:flex">
          {workspaceEmoji && (
            <span className="shrink-0 text-sm leading-none">
              {workspaceEmoji}
            </span>
          )}
          <span className="truncate">{workspaceName}</span>
        </span>
        {branchName && (
          <button
            type="button"
            onClick={onToggleGitPanel}
            aria-pressed={gitPanelOpen}
            title={
              gitPanelOpen
                ? "Fechar painel de alterações e histórico"
                : "Ver alterações pendentes e histórico da branch"
            }
            className={`inline-flex max-w-[180px] cursor-pointer items-center gap-1 rounded-md border px-2 py-0.5 font-mono text-[11px] transition ${
              gitPanelOpen
                ? "border-accent-ring bg-accent-soft text-accent-text shadow-xs"
                : "border-line bg-badge text-accent-text hover:border-accent-ring hover:bg-accent-soft"
            }`}
          >
            <GitBranch className="h-3 w-3 shrink-0" />
            <span className="truncate">{branchName}</span>
          </button>
        )}
      </div>
    </header>
  );
});
