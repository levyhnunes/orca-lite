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
      title="Appearance & Theme"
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
                className={`group flex flex-col overflow-hidden rounded-xl border text-left transition ${
                  isActive
                    ? "border-accent ring-1 ring-inset ring-accent-ring bg-accent-soft"
                    : "border-line bg-input hover:border-line-strong hover:bg-surface-hover"
                }`}
              >
                <div
                  data-theme={theme.id}
                  data-terminal-theme={
                    terminalDefaultTheme ? "native" : undefined
                  }
                  className="flex h-16 w-full overflow-hidden border-b border-line bg-terminal"
                >
                  <div className="flex w-10 shrink-0 flex-col gap-1.5 border-r border-line bg-sidebar p-2">
                    <span className="h-1.5 w-full rounded-full bg-accent-icon opacity-90" />
                    <span className="h-1.5 w-4/5 rounded-full bg-fg opacity-35" />
                    <span className="h-1.5 w-3/5 rounded-full bg-fg opacity-25" />
                  </div>
                  <div className="flex min-w-0 flex-1 flex-col">
                    <div className="flex h-4 items-center gap-1 border-b border-line bg-header px-2">
                      <span className="h-1.5 w-6 rounded-full bg-accent-icon opacity-80" />
                      <span className="h-1.5 w-4 rounded-full bg-fg opacity-25" />
                    </div>
                    <div className="flex flex-1 flex-col justify-center gap-1.5 px-2.5">
                      <div className="flex items-center gap-1">
                        <span
                          className={`h-1.5 w-2 rounded-full ${
                            terminalDefaultTheme
                              ? "bg-emerald-400"
                              : "bg-accent-icon"
                          }`}
                        />
                        <span
                          className={`h-1.5 w-12 rounded-full opacity-75 ${
                            terminalDefaultTheme ? "bg-zinc-200" : "bg-fg"
                          }`}
                        />
                      </div>
                      <span
                        className={`h-1.5 w-16 rounded-full opacity-35 ${
                          terminalDefaultTheme ? "bg-zinc-200" : "bg-fg"
                        }`}
                      />
                    </div>
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 px-3 py-2.5">
                  <div className="min-w-0">
                    <div className="truncate text-xs font-semibold text-fg">
                      {theme.name}
                    </div>
                    <div className="truncate text-[10px] text-fg-muted">
                      {theme.description}
                    </div>
                  </div>
                  {isActive && (
                    <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-accent text-accent-fg">
                      <Check className="h-3 w-3" />
                    </span>
                  )}
                </div>
              </button>
            );
          })}
        </div>

        <label className="flex cursor-pointer items-start gap-2.5 rounded-lg border border-line-subtle bg-input px-3 py-2.5 transition hover:border-line">
          <input
            type="checkbox"
            checked={terminalDefaultTheme}
            onChange={(e) => setTerminalDefaultTheme(e.target.checked)}
            className="mt-0.5 rounded border-line bg-surface accent-accent"
          />
          <div className="min-w-0">
            <div className="text-xs font-medium text-fg">
              Use native terminal default
            </div>
            <div className="mt-0.5 text-[11px] leading-snug text-fg-muted">
              Keeps the terminal in its default palette instead of following the
              Orca Lite theme.
            </div>
          </div>
        </label>

        <div className="flex items-center justify-end pt-1">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg px-3 py-1.5 text-xs font-medium text-fg-muted hover:bg-surface-hover hover:text-fg"
          >
            Close
          </button>
        </div>
      </div>
    </Modal>
  );
}
