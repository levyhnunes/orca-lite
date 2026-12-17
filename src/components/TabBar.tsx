import { memo, useCallback, useEffect, useState } from "react";
import { GitBranch, Plus, Terminal, X } from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { AgentStatus, TerminalTab } from "../types";
import { AgentStatusBadge } from "./AgentStatusBadge";

interface TabBarProps {
  workspacePath: string;
  branchName: string | null;
  isGitRepo: boolean;
  gitPanelOpen: boolean;
  onToggleGitPanel: () => void;
  onFocusTerminal: () => void;
  tabs: TerminalTab[];
  activeTabId: string | null;
}

const ACTIVE_TAB_TOP_BORDER: Record<AgentStatus, string> = {
  idle: "border-t-accent",
  working: "border-t-accent",
  waiting: "border-t-amber-500",
  done: "border-t-emerald-500",
};

const INACTIVE_TAB_TOP_BORDER: Record<AgentStatus, string> = {
  idle: "border-t-transparent",
  working: "border-t-accent/70",
  waiting: "border-t-amber-500/80",
  done: "border-t-emerald-500/70",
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
  onFocusTerminal: () => void;
  onStartEditing: (tabId: string) => void;
  onCommitEditing: (tabId: string, title: string) => void;
  onCancelEditing: () => void;
}

const TabItem = memo(function TabItem({
  tab,
  workspacePath,
  isActive,
  isEditing,
  onFocusTerminal,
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

  const tabClass = isActive
    ? `${ACTIVE_TAB_TOP_BORDER[agentStatus]} border-b-terminal bg-terminal text-fg`
    : `${INACTIVE_TAB_TOP_BORDER[agentStatus]} border-b-line-subtle bg-tab-inactive text-fg-muted hover:bg-tab-hover hover:text-fg-secondary`;

  const dotClass =
    AGENT_DOT_TONE[agentStatus] ??
    (tab.status === "running" ? "bg-emerald-500" : "bg-fg-muted");

  return (
    <div
      onClick={() => {
        onFocusTerminal();
        setActiveTab(workspacePath, tab.id);
      }}
      onDoubleClick={() => onStartEditing(tab.id)}
      className={`group relative flex h-full min-w-[110px] max-w-[240px] shrink-0 cursor-pointer items-center gap-1.5 border-t-[2px] border-r border-b border-r-line-subtle px-3 text-[12px] transition-colors ${tabClass}`}
    >
      <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${dotClass}`} />
      <Terminal className="h-3.5 w-3.5 shrink-0 opacity-75" />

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
          className="w-24 rounded-[2px] bg-input px-1 py-0.5 text-[12px] text-fg outline-none ring-1 ring-accent"
        />
      ) : (
        <span className="truncate" title="Double-click to rename">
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
        title="Close tab (⌘W)"
        className={`ml-auto rounded-[3px] p-0.5 text-fg-muted transition hover:bg-surface-hover hover:text-fg ${
          isActive
            ? "opacity-80 hover:opacity-100"
            : "opacity-0 group-hover:opacity-100"
        }`}
      >
        <X className="h-3 w-3" />
      </button>
    </div>
  );
});

export const TabBar = memo(function TabBar({
  workspacePath,
  branchName,
  isGitRepo,
  gitPanelOpen,
  onToggleGitPanel,
  onFocusTerminal,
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
    <div className="flex h-[35px] shrink-0 select-none items-stretch justify-between bg-tab-inactive">
      <div className="vscode-tabs-scroll flex min-w-0 flex-1 items-stretch overflow-x-auto overflow-y-hidden">
        {tabs.map((tab) => (
          <TabItem
            key={tab.id}
            tab={tab}
            workspacePath={workspacePath}
            isActive={!gitPanelOpen && tab.id === activeTabId}
            isEditing={editingTabId === tab.id}
            onFocusTerminal={onFocusTerminal}
            onStartEditing={startEditing}
            onCommitEditing={commitEditing}
            onCancelEditing={cancelEditing}
          />
        ))}

        <button
          type="button"
          onClick={() => {
            onFocusTerminal();
            createTab(workspacePath);
          }}
          title="New terminal tab (⌘T)"
          className="flex w-[32px] shrink-0 items-center justify-center border-b border-b-line-subtle text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
        >
          <Plus className="h-3.5 w-3.5" />
        </button>

        <div className="min-w-0 flex-1 border-b border-b-line-subtle" />
      </div>

      {/* Editor Group Right Actions */}
      {isGitRepo && branchName && (
        <div className="flex shrink-0 items-center border-b border-b-line-subtle px-2">
          <button
            type="button"
            onClick={onToggleGitPanel}
            aria-pressed={gitPanelOpen}
            title={
              gitPanelOpen
                ? "Back to terminal (⌘⇧G)"
                : "Open Source Control & Diff view (⌘⇧G)"
            }
            className={`inline-flex h-[24px] max-w-[220px] cursor-pointer items-center gap-1.5 rounded-[3px] px-2 font-mono text-[11px] transition-colors ${
              gitPanelOpen
                ? "bg-accent-soft text-accent-text"
                : "text-fg-secondary hover:bg-surface-hover hover:text-fg"
            }`}
          >
            <GitBranch className="h-3 w-3 shrink-0 text-accent-icon" />
            <span className="truncate">{branchName}</span>
            <span
              className={`hidden shrink-0 font-mono text-[10px] sm:inline ${
                gitPanelOpen ? "text-accent-text/70" : "text-fg-muted/80"
              }`}
            >
              ⌘⇧G
            </span>
          </button>
        </div>
      )}
    </div>
  );
});
