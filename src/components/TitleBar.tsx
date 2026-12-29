import { memo } from "react";
import { FolderPlus, PanelLeft, PanelRight } from "lucide-react";
import { formatTooltip, IS_MAC } from "../lib/shortcuts";
import { useAppStore } from "../store/useAppStore";
import { ProjectFilterMenu } from "./ProjectFilterMenu";

interface TitleBarProps {
  workspaceName: string | null;
  workspaceEmoji: string | null;
  branchName: string | null;
  isGitRepo: boolean;
  sidebarCollapsed: boolean;
  gitPanelOpen: boolean;
  onToggleGitPanel: () => void;
  onAddProject: () => void;
}

export const TitleBar = memo(function TitleBar({
  workspaceName,
  workspaceEmoji,
  branchName,
  isGitRepo,
  sidebarCollapsed,
  gitPanelOpen,
  onToggleGitPanel,
  onAddProject,
}: TitleBarProps) {
  const keybindings = useAppStore((s) => s.keybindings);

  return (
    <header
      data-tauri-drag-region
      className={`flex h-[35px] shrink-0 select-none items-center justify-between gap-2 border-b border-line-subtle bg-titlebar pr-2 ${
        IS_MAC ? "pl-[78px]" : "pl-2"
      }`}
    >
      {/* Left drag spacer balancing right-side layout controls */}
      <div
        data-tauri-drag-region
        className="hidden w-20 shrink-0 items-center sm:flex"
      />

      {/* Centered VS Code Command Center */}
      <div
        data-tauri-drag-region
        className="flex min-w-0 flex-1 items-center justify-center px-2"
      >
        <ProjectFilterMenu
          workspaceName={workspaceName}
          workspaceEmoji={workspaceEmoji}
          branchName={branchName}
          onAddProject={onAddProject}
        />
      </div>

      {/* Right VS Code Workbench Layout Controls */}
      <div className="flex shrink-0 items-center gap-0.5">
        <button
          type="button"
          onClick={() => {
            const store = useAppStore.getState();
            store.showShortcutHint("toggleSidebar");
            store.toggleSidebar();
          }}
          title={formatTooltip(
            sidebarCollapsed
              ? "Show Primary Side Bar"
              : "Hide Primary Side Bar",
            "toggleSidebar",
            keybindings,
          )}
          aria-pressed={!sidebarCollapsed}
          className={`flex h-6 w-6 items-center justify-center rounded-[4px] transition ${
            !sidebarCollapsed
              ? "bg-surface-hover text-fg"
              : "text-fg-muted hover:bg-surface-hover hover:text-fg"
          }`}
        >
          <PanelLeft className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("toggleGitPanel");
            onToggleGitPanel();
          }}
          disabled={!isGitRepo}
          title={
            !isGitRepo
              ? "Source Control available for Git repositories"
              : formatTooltip(
                  gitPanelOpen
                    ? "Hide Source Control Panel"
                    : "Show Source Control Panel",
                  "toggleGitPanel",
                  keybindings,
                )
          }
          aria-pressed={gitPanelOpen}
          className={`flex h-6 w-6 items-center justify-center rounded-[4px] transition disabled:cursor-not-allowed disabled:opacity-35 ${
            gitPanelOpen
              ? "bg-surface-hover text-fg"
              : "text-fg-muted hover:bg-surface-hover hover:text-fg"
          }`}
        >
          <PanelRight className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => {
            useAppStore.getState().showShortcutHint("addProject");
            onAddProject();
          }}
          title={formatTooltip("Open Project Folder", "addProject", keybindings)}
          className="flex h-6 w-6 items-center justify-center rounded-[4px] text-fg-muted transition hover:bg-surface-hover hover:text-fg"
        >
          <FolderPlus className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
});
