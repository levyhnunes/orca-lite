import { Bot, FolderPlus, Keyboard, Palette, Terminal } from "lucide-react";
import {
  formatShortcutPair,
  formatShortcutTokens,
  type ShortcutActionId,
} from "../lib/shortcuts";
import { useAppStore } from "../store/useAppStore";

interface EmptyStateProps {
  onAddProject: () => void;
  onOpenThemeModal: () => void;
  onOpenAgentHooksModal: () => void;
  onOpenShortcutsModal: () => void;
}

const SINGLE_SHORTCUTS: ReadonlyArray<{
  label: string;
  actionId: ShortcutActionId;
}> = [
  { label: "Open Project Folder", actionId: "addProject" },
  { label: "Filter Explorer Projects", actionId: "openProjectFilter" },
  { label: "Toggle Primary Side Bar", actionId: "toggleSidebar" },
  { label: "Toggle Source Control", actionId: "toggleGitPanel" },
  { label: "New Terminal Tab", actionId: "newTab" },
  { label: "Close Active Tab", actionId: "closeTab" },
];

export function EmptyState({
  onAddProject,
  onOpenThemeModal,
  onOpenAgentHooksModal,
  onOpenShortcutsModal,
}: EmptyStateProps) {
  const keybindings = useAppStore((s) => s.keybindings);
  const worktreePair = formatShortcutPair(
    "prevWorktree",
    "nextWorktree",
    keybindings,
  );
  const projectPair = formatShortcutPair(
    "prevProject",
    "nextProject",
    keybindings,
  );
  const zoomPair = formatShortcutPair("zoomIn", "zoomOut", keybindings);

  const shortcutItems: Array<{ label: string; tokens: string[] }> = [
    ...SINGLE_SHORTCUTS.map((item) => ({
      label: item.label,
      tokens: formatShortcutTokens(item.actionId, keybindings),
    })),
    {
      label: "Switch Worktree",
      tokens: worktreePair ? [worktreePair] : [],
    },
    {
      label: "Switch Project",
      tokens: projectPair ? [projectPair] : [],
    },
    {
      label: "Zoom Terminal In / Out",
      tokens: zoomPair ? [zoomPair] : [],
    },
  ];

  return (
    <div className="flex h-full w-full flex-col items-center justify-center bg-app px-8 select-none">
      <div className="w-full max-w-[600px]">
        <div className="mb-8 flex items-center gap-3">
          <div className="flex h-10 w-10 items-center justify-center rounded-[4px] border border-line bg-surface text-accent-icon">
            <Terminal className="h-5 w-5" strokeWidth={1.6} />
          </div>
          <div>
            <h1 className="text-[22px] font-light tracking-tight text-fg">
              Orca Lite
            </h1>
            <p className="text-[12px] text-fg-muted">
              Fast Native Workspaces, Terminals & Git Worktrees
            </p>
          </div>
        </div>

        <div className="grid grid-cols-1 gap-8 sm:grid-cols-2">
          {/* Start actions — VS Code Welcome style */}
          <div>
            <h2 className="mb-3 text-[13px] font-medium text-fg">Start</h2>
            <div className="space-y-1.5">
              <button
                type="button"
                onClick={() => {
                  useAppStore.getState().showShortcutHint("addProject");
                  onAddProject();
                }}
                className="flex w-full items-center gap-2 rounded-[3px] px-1.5 py-1 text-left text-[12px] text-accent-text transition-colors hover:bg-surface-hover"
              >
                <FolderPlus className="h-4 w-4 shrink-0" strokeWidth={1.6} />
                <span>Open Folder...</span>
              </button>

              <button
                type="button"
                onClick={onOpenThemeModal}
                className="flex w-full items-center gap-2 rounded-[3px] px-1.5 py-1 text-left text-[12px] text-accent-text transition-colors hover:bg-surface-hover"
              >
                <Palette className="h-4 w-4 shrink-0" strokeWidth={1.6} />
                <span>Color Theme...</span>
              </button>

              <button
                type="button"
                onClick={onOpenAgentHooksModal}
                className="flex w-full items-center gap-2 rounded-[3px] px-1.5 py-1 text-left text-[12px] text-accent-text transition-colors hover:bg-surface-hover"
              >
                <Bot className="h-4 w-4 shrink-0" strokeWidth={1.6} />
                <span>Configure Agent Hooks...</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  useAppStore.getState().showShortcutHint("openShortcuts");
                  onOpenShortcutsModal();
                }}
                className="flex w-full items-center gap-2 rounded-[3px] px-1.5 py-1 text-left text-[12px] text-accent-text transition-colors hover:bg-surface-hover"
              >
                <Keyboard className="h-4 w-4 shrink-0" strokeWidth={1.6} />
                <span>Keyboard Shortcuts...</span>
              </button>
            </div>
          </div>

          {/* Keyboard Shortcuts — VS Code Watermark style */}
          <div>
            <h2 className="mb-3 text-[13px] font-medium text-fg">
              Keyboard Shortcuts
            </h2>
            <div className="space-y-2.5 text-[12px] text-fg-muted">
              {shortcutItems.map((item) => (
                <div
                  key={item.label}
                  className="flex items-center justify-between gap-4"
                >
                  <span>{item.label}</span>
                  {item.tokens.length > 0 && (
                    <span className="flex shrink-0 items-center gap-1">
                      {item.tokens.map((token, idx) => (
                        <kbd
                          key={`${item.label}-${idx}`}
                          className="rounded-[4px] border border-line-strong bg-surface px-2 py-0.5 font-mono text-[12px] font-medium leading-none tracking-[0.03em] text-fg"
                        >
                          {token}
                        </kbd>
                      ))}
                    </span>
                  )}
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
