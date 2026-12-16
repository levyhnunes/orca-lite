import { Check, Palette } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { THEMES } from "../lib/themes";
import { useAppStore } from "../store/useAppStore";
import { Modal } from "./Modal";

interface ThemeModalProps {
  onClose: () => void;
}

export function ThemeModal({ onClose }: ThemeModalProps) {
  const { currentTheme, terminalDefaultTheme } = useAppStore(
    useShallow((s) => ({
      currentTheme: s.theme,
      terminalDefaultTheme: s.terminalDefaultTheme,
    })),
  );
  const { setTheme, setTerminalDefaultTheme } = useAppStore.getState();

  return (
    <Modal
      title="Color Theme"
      icon={<Palette className="h-4 w-4 text-accent-icon" />}
      onClose={onClose}
    >
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-2.5">
          {THEMES.map((theme) => {
            const isActive = currentTheme === theme.id;

            return (
              <button
                key={theme.id}
                type="button"
                onClick={() => setTheme(theme.id)}
                className={`group flex flex-col overflow-hidden rounded-[4px] border text-left transition ${
                  isActive
                    ? "border-accent bg-accent-soft ring-1 ring-inset ring-accent"
                    : "border-line bg-input/60 hover:border-line-strong hover:bg-surface-hover"
                }`}
              >
                {/* Mini VS Code Workbench preview */}
                <div
                  data-theme={theme.id}
                  data-terminal-theme={
                    terminalDefaultTheme ? "native" : undefined
                  }
                  className="flex h-[68px] w-full flex-col overflow-hidden border-b border-line bg-terminal"
                >
                  {/* Mini title bar */}
                  <div className="flex h-2.5 shrink-0 items-center justify-center border-b border-line-subtle bg-titlebar px-1.5">
                    <span className="h-1 w-10 rounded-[1px] bg-fg opacity-20" />
                  </div>

                  {/* Mini workbench body */}
                  <div className="flex min-h-0 flex-1">
                    {/* Mini activity bar */}
                    <div className="flex w-2.5 shrink-0 flex-col items-center gap-1 border-r border-line-subtle bg-activitybar pt-1">
                      <span className="h-1 w-1 bg-accent" />
                      <span className="h-1 w-1 bg-fg opacity-30" />
                    </div>
                    {/* Mini sidebar */}
                    <div className="flex w-9 shrink-0 flex-col gap-1 border-r border-line-subtle bg-sidebar p-1.5">
                      <span className="h-1 w-full bg-list-active" />
                      <span className="h-1 w-4/5 bg-fg opacity-35" />
                      <span className="h-1 w-3/5 bg-fg opacity-20" />
                    </div>
                    {/* Mini editor + tabs */}
                    <div className="flex min-w-0 flex-1 flex-col">
                      <div className="flex h-3 items-stretch border-b border-line-subtle bg-tab-inactive">
                        <div className="flex w-9 items-center border-t-[1.5px] border-t-accent border-r border-r-line-subtle bg-terminal px-1">
                          <span className="h-1 w-5 bg-fg opacity-65" />
                        </div>
                        <div className="flex w-7 items-center border-r border-r-line-subtle px-1">
                          <span className="h-1 w-4 bg-fg opacity-25" />
                        </div>
                      </div>
                      <div className="flex flex-1 flex-col justify-center gap-1 px-2">
                        <div className="flex items-center gap-1">
                          <span
                            className={`h-1 w-2 ${
                              terminalDefaultTheme
                                ? "bg-emerald-400"
                                : "bg-accent-icon"
                            }`}
                          />
                          <span
                            className={`h-1 w-10 opacity-75 ${
                              terminalDefaultTheme ? "bg-zinc-200" : "bg-fg"
                            }`}
                          />
                        </div>
                        <span
                          className={`h-1 w-14 opacity-35 ${
                            terminalDefaultTheme ? "bg-zinc-200" : "bg-fg"
                          }`}
                        />
                      </div>
                    </div>
                  </div>

                  {/* Mini status bar */}
                  <div className="flex h-2 shrink-0 items-center border-t border-line-subtle bg-statusbar">
                    <span className="h-full w-4 bg-statusbar-badge" />
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 px-2.5 py-2">
                  <div className="min-w-0">
                    <div className="truncate text-[12px] font-medium text-fg">
                      {theme.name}
                    </div>
                    <div className="truncate text-[10px] text-fg-muted">
                      {theme.description}
                    </div>
                  </div>
                  {isActive && (
                    <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-[2px] bg-accent text-accent-fg">
                      <Check className="h-3 w-3" />
                    </span>
                  )}
                </div>
              </button>
            );
          })}
        </div>

        <label className="flex cursor-pointer items-start gap-2.5 rounded-[4px] border border-line-subtle bg-input/60 px-3 py-2.5 transition hover:border-line">
          <input
            type="checkbox"
            checked={terminalDefaultTheme}
            onChange={(e) => setTerminalDefaultTheme(e.target.checked)}
            className="mt-0.5 rounded-[2px] border-line bg-surface accent-accent"
          />
          <div className="min-w-0">
            <div className="text-[12px] font-medium text-fg">
              Use native terminal default
            </div>
            <div className="mt-0.5 text-[11px] leading-snug text-fg-muted">
              Keeps the terminal in its default palette instead of following the
              workbench color theme.
            </div>
          </div>
        </label>

        <div className="flex items-center justify-end pt-1">
          <button
            type="button"
            onClick={onClose}
            className="rounded-[2px] border border-line bg-surface px-3 py-1.5 text-[12px] font-medium text-fg transition hover:bg-surface-hover"
          >
            Close
          </button>
        </div>
      </div>
    </Modal>
  );
}
