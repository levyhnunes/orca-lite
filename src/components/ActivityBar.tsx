import { memo, useMemo } from "react";
import {
  Bot,
  Files,
  FolderPlus,
  GitBranch,
  Keyboard,
  Palette,
} from "lucide-react";
import { formatTooltip } from "../lib/shortcuts";
import { useAppStore } from "../store/useAppStore";

interface ActivityBarProps {
  sidebarCollapsed: boolean;
  isGitRepo: boolean;
  gitPanelOpen: boolean;
  onToggleGitPanel: () => void;
  onAddProject: () => void;
  onOpenAgentHooksModal: () => void;
  onOpenShortcutsModal: () => void;
  onOpenThemeModal: () => void;
}

const ActivityAgentDot = memo(function ActivityAgentDot() {
  const summaries = useAppStore((s) => s.agentSummaryByWorkspace);

  const badge = useMemo(() => {
    let waiting = 0;
    let working = 0;
    let done = 0;
    for (const s of Object.values(summaries)) {
      if (s.status === "waiting") waiting += s.count;
      else if (s.status === "working") working += s.count;
      else if (s.status === "done") done += s.count;
    }
    if (waiting > 0) {
      return { count: waiting, className: "bg-amber-500 text-black" };
    }
    if (working > 0) {
      return { count: working, className: "bg-accent text-accent-fg" };
    }
    if (done > 0) {
      return { count: done, className: "bg-emerald-500 text-black" };
    }
    return null;
  }, [summaries]);

  if (!badge) return null;

  return (
    <span className="pointer-events-none absolute right-2 bottom-2 flex h-4 min-w-4 items-center justify-center rounded-full px-1 font-mono text-[9px] font-bold leading-none shadow-xs">
      <span
        className={`flex h-4 min-w-4 items-center justify-center rounded-full px-1 ${badge.className}`}
      >
        {badge.count}
      </span>
    </span>
  );
});

export const ActivityBar = memo(function ActivityBar({
  sidebarCollapsed,
  isGitRepo,
  gitPanelOpen,
  onToggleGitPanel,
  onAddProject,
  onOpenAgentHooksModal,
  onOpenShortcutsModal,
  onOpenThemeModal,
}: ActivityBarProps) {
  const keybindings = useAppStore((s) => s.keybindings);
  const explorerActive = !sidebarCollapsed;

  return (
    <nav
      aria-label="Activity Bar"
      className="flex h-full w-12 shrink-0 select-none flex-col items-center justify-between border-r border-line-subtle bg-activitybar"
    >
      <div className="flex w-full flex-col items-center">
        <button
          type="button"
          onClick={() => {
            const store = useAppStore.getState();
            store.showShortcutHint("toggleSidebar");
            store.toggleSidebar();
          }}
          title={formatTooltip("Workspaces Explorer", "toggleSidebar", keybindings)}
          aria-pressed={explorerActive}
          className={`relative flex h-12 w-full items-center justify-center transition-colors ${
            explorerActive ? "text-fg" : "text-fg-muted hover:text-fg"
          }`}
        >
          {explorerActive && (
            <span className="absolute top-0 bottom-0 left-0 w-[2px] bg-accent" />
          )}
          <Files className="h-[22px] w-[22px]" strokeWidth={1.6} />
        </button>

        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("toggleGitPanel");
            onToggleGitPanel();
          }}
          disabled={!isGitRepo}
          title={
            isGitRepo
              ? formatTooltip(
                  "Source Control — Changes & History",
                  "toggleGitPanel",
                  keybindings,
                )
              : "Source Control (open a Git repository)"
          }
          aria-pressed={gitPanelOpen}
          className={`relative flex h-12 w-full items-center justify-center transition-colors disabled:cursor-not-allowed disabled:opacity-35 ${
            gitPanelOpen ? "text-fg" : "text-fg-muted hover:text-fg"
          }`}
        >
          {gitPanelOpen && (
            <span className="absolute top-0 bottom-0 left-0 w-[2px] bg-accent" />
          )}
          <GitBranch className="h-[22px] w-[22px]" strokeWidth={1.6} />
        </button>

        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("addProject");
            onAddProject();
          }}
          title={formatTooltip("Open Project Folder", "addProject", keybindings)}
          className="relative flex h-12 w-full items-center justify-center text-fg-muted transition-colors hover:text-fg"
        >
          <FolderPlus className="h-[20px] w-[20px]" strokeWidth={1.6} />
        </button>
      </div>

      <div className="flex w-full flex-col items-center pb-1">
        <button
          type="button"
          onClick={onOpenAgentHooksModal}
          title="Agent Status & Hooks"
          className="relative flex h-12 w-full items-center justify-center text-fg-muted transition-colors hover:text-fg"
        >
          <Bot className="h-[20px] w-[20px]" strokeWidth={1.6} />
          <ActivityAgentDot />
        </button>

        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("openShortcuts");
            onOpenShortcutsModal();
          }}
          title={formatTooltip(
            "Keyboard Shortcuts",
            "openShortcuts",
            keybindings,
          )}
          className="relative flex h-12 w-full items-center justify-center text-fg-muted transition-colors hover:text-fg"
        >
          <Keyboard className="h-[20px] w-[20px]" strokeWidth={1.6} />
        </button>

        <button
          type="button"
          onClick={onOpenThemeModal}
          title="Color Theme & Appearance"
          className="relative flex h-12 w-full items-center justify-center text-fg-muted transition-colors hover:text-fg"
        >
          <Palette className="h-[20px] w-[20px]" strokeWidth={1.6} />
        </button>
      </div>
    </nav>
  );
});
