import { Bot, FolderPlus, Palette, Terminal } from "lucide-react";

interface EmptyStateProps {
  onAddProject: () => void;
  onOpenThemeModal: () => void;
  onOpenAgentHooksModal: () => void;
}

const SHORTCUTS = [
  { label: "Open Project Folder", keys: ["⌘", "O"] },
  { label: "Filter Explorer Projects", keys: ["⌘", "P"] },
  { label: "Toggle Primary Side Bar", keys: ["⌘", "B"] },
  { label: "Toggle Source Control", keys: ["⌘", "⇧", "G"] },
  { label: "New Terminal Tab", keys: ["⌘", "T"] },
  { label: "Close Active Tab", keys: ["⌘", "W"] },
  { label: "Zoom Terminal In / Out", keys: ["⌘", "+ / −"] },
] as const;

export function EmptyState({
  onAddProject,
  onOpenThemeModal,
  onOpenAgentHooksModal,
}: EmptyStateProps) {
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
                onClick={onAddProject}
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
            </div>
          </div>

          {/* Keyboard Shortcuts — VS Code Watermark style */}
          <div>
            <h2 className="mb-3 text-[13px] font-medium text-fg">
              Keyboard Shortcuts
            </h2>
            <div className="space-y-2 text-[11.5px] text-fg-muted">
              {SHORTCUTS.map((item) => (
                <div
                  key={item.label}
                  className="flex items-center justify-between gap-4"
                >
                  <span>{item.label}</span>
                  <span className="flex shrink-0 items-center gap-1">
                    {item.keys.map((key) => (
                      <kbd
                        key={key}
                        className="rounded-[3px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[10px] leading-none text-fg-secondary"
                      >
                        {key}
                      </kbd>
                    ))}
                  </span>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
