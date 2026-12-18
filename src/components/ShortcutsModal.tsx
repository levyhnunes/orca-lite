import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Ban,
  Keyboard,
  RotateCcw,
  Search,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import {
  eventToChord,
  findConflictingAction,
  formatChord,
  formatChordTokens,
  formatSelectTabRangeTokens,
  getDangerousBindingWarning,
  getEffectiveChord,
  hasPrimaryModifier,
  IS_MAC,
  parseChord,
  SHORTCUT_CATEGORIES,
  SHORTCUT_DEFINITIONS,
  type ShortcutActionId,
  type ShortcutCategory,
  type ShortcutDefinition,
} from "../lib/shortcuts";
import { useAppStore } from "../store/useAppStore";
import { Modal } from "./Modal";

interface ShortcutsModalProps {
  onClose: () => void;
}

interface PendingConfirmation {
  actionId: ShortcutActionId;
  actionLabel: string;
  chord: string;
  conflict: ShortcutDefinition | null;
  warning: string | null;
}

export function ShortcutsModal({ onClose }: ShortcutsModalProps) {
  const { keybindings, shortcutHints } = useAppStore(
    useShallow((s) => ({
      keybindings: s.keybindings,
      shortcutHints: s.shortcutHints,
    })),
  );
  const {
    setKeybinding,
    resetKeybinding,
    resetAllKeybindings,
    setShortcutHints,
  } = useAppStore.getState();

  const [query, setQuery] = useState("");
  const [recordingActionId, setRecordingActionId] =
    useState<ShortcutActionId | null>(null);
  const [recordingError, setRecordingError] = useState<string | null>(null);
  const [pending, setPending] = useState<PendingConfirmation | null>(null);

  const customCount = Object.keys(keybindings).length;
  const selectTabTokens = useMemo(() => formatSelectTabRangeTokens(), []);
  const selectTabSearchText = selectTabTokens.join(" ").toLowerCase();

  useEffect(() => {
    if (!recordingActionId) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setRecordingActionId(null);
        setRecordingError(null);
        return;
      }

      const chord = eventToChord(e);
      if (!chord) return;

      e.preventDefault();
      e.stopPropagation();

      const parsed = parseChord(chord);
      if (!parsed || !hasPrimaryModifier(parsed)) {
        setRecordingError(
          IS_MAC
            ? "Include a modifier key (⌘, ⌃, or ⌥) so normal terminal typing is not intercepted."
            : "Include a modifier key (Ctrl, Alt, or Super) so normal terminal typing is not intercepted.",
        );
        return;
      }

      const conflict = findConflictingAction(
        recordingActionId,
        chord,
        keybindings,
      );
      const warning = getDangerousBindingWarning(chord);

      setRecordingActionId(null);
      setRecordingError(null);

      if (conflict || warning) {
        const def = SHORTCUT_DEFINITIONS.find(
          (item) => item.id === recordingActionId,
        );
        setPending({
          actionId: recordingActionId,
          actionLabel: def?.label ?? recordingActionId,
          chord,
          conflict,
          warning,
        });
        return;
      }

      setKeybinding(recordingActionId, chord);
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [keybindings, recordingActionId, setKeybinding]);

  const grouped = useMemo(() => {
    const q = query.trim().toLowerCase();
    const sections: Array<{
      category: ShortcutCategory;
      items: ShortcutDefinition[];
      includeSelectTabRange: boolean;
    }> = [];

    for (const category of SHORTCUT_CATEGORIES) {
      const items = SHORTCUT_DEFINITIONS.filter((def) => {
        if (def.category !== category) return false;
        if (!q) return true;
        const effective = getEffectiveChord(def.id, keybindings);
        const formatted = (formatChord(effective) ?? "unassigned").toLowerCase();
        return (
          def.label.toLowerCase().includes(q) ||
          category.toLowerCase().includes(q) ||
          formatted.includes(q)
        );
      });

      const includeSelectTabRange =
        category === "Tabs" &&
        (!q ||
          "switch to tab 1–9".includes(q) ||
          "switch to tab 1-9".includes(q) ||
          "tabs".includes(q) ||
          selectTabSearchText.includes(q));

      if (items.length > 0 || includeSelectTabRange) {
        sections.push({ category, items, includeSelectTabRange });
      }
    }

    return sections;
  }, [keybindings, query, selectTabSearchText]);

  const startRecording = (actionId: ShortcutActionId) => {
    setPending(null);
    setRecordingError(null);
    setRecordingActionId((current) => (current === actionId ? null : actionId));
  };

  const confirmPending = () => {
    if (!pending) return;
    setKeybinding(pending.actionId, pending.chord, Boolean(pending.conflict));
    setPending(null);
  };

  return (
    <Modal
      title="Keyboard Shortcuts"
      icon={<Keyboard className="h-4 w-4 text-accent-icon" />}
      maxWidthClass="max-w-xl"
      onClose={onClose}
    >
      <div className="space-y-3">
        {/* Search + Reset All toolbar */}
        <div className="flex items-center gap-2">
          <div className="flex min-w-0 flex-1 items-center gap-2 rounded-[4px] border border-line bg-input px-2.5 py-1.5 focus-within:border-accent">
            <Search className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search shortcuts by action or key..."
              className="min-w-0 flex-1 bg-transparent text-[12px] text-fg outline-none placeholder:text-fg-muted"
            />
            {query && (
              <button
                type="button"
                onClick={() => setQuery("")}
                title="Clear search"
                className="rounded-[2px] p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>

          <button
            type="button"
            disabled={customCount === 0}
            onClick={() => {
              setRecordingActionId(null);
              setRecordingError(null);
              setPending(null);
              resetAllKeybindings();
            }}
            title="Restore all shortcuts to platform defaults"
            className="flex shrink-0 items-center gap-1.5 rounded-[4px] border border-line bg-surface px-2.5 py-1.5 text-[11.5px] text-fg transition hover:bg-surface-hover disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RotateCcw className="h-3 w-3" />
            <span>Reset All</span>
          </button>
        </div>

        {/* Inline recording validation error */}
        {recordingError && (
          <div className="flex items-start gap-2 rounded-[4px] border border-red-500/35 bg-danger-soft px-3 py-2 text-[11.5px] text-danger-text">
            <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span className="leading-snug">{recordingError}</span>
          </div>
        )}

        {/* Inline conflict / terminal-risk confirmation */}
        {pending && (
          <div className="space-y-2 rounded-[4px] border border-amber-500/40 bg-amber-500/10 px-3 py-2.5 text-[11.5px] text-fg">
            <div className="flex items-start gap-2">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-500" />
              <div className="min-w-0 space-y-1">
                {pending.conflict && (
                  <p className="leading-snug">
                    <span className="font-mono font-medium">
                      {formatChord(pending.chord)}
                    </span>{" "}
                    is already assigned to{" "}
                    <span className="font-medium">{pending.conflict.label}</span>.
                    Replacing it will unassign{" "}
                    <span className="font-medium">{pending.conflict.label}</span>.
                  </p>
                )}
                {pending.warning && (
                  <p className="leading-snug text-fg-secondary">
                    {pending.warning}
                  </p>
                )}
              </div>
            </div>
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setPending(null)}
                className="rounded-[3px] border border-line bg-surface px-2.5 py-1 text-[11px] text-fg transition hover:bg-surface-hover"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={confirmPending}
                className="rounded-[3px] bg-accent px-2.5 py-1 text-[11px] font-medium text-accent-fg transition hover:bg-accent-hover"
              >
                {pending.conflict
                  ? `Replace for ${pending.actionLabel}`
                  : "Use Anyway"}
              </button>
            </div>
          </div>
        )}

        {/* Categorized shortcuts list */}
        <div className="max-h-[340px] space-y-3 overflow-y-auto pr-1">
          {grouped.length === 0 ? (
            <div className="py-8 text-center text-[12px] text-fg-muted">
              No shortcuts match &ldquo;{query}&rdquo;.
            </div>
          ) : (
            grouped.map((section) => (
              <div key={section.category}>
                <div className="mb-1 px-1 text-[10.5px] font-semibold uppercase tracking-[0.06em] text-fg-muted">
                  {section.category}
                </div>
                <div className="divide-y divide-line-subtle rounded-[4px] border border-line-subtle bg-input/45">
                  {section.items.map((def) => {
                    const effective = getEffectiveChord(def.id, keybindings);
                    const tokens = formatChordTokens(effective);
                    const isCustomized = def.id in keybindings;
                    const isRecording = recordingActionId === def.id;

                    return (
                      <div
                        key={def.id}
                        className="flex items-center justify-between gap-3 px-3 py-2 text-[12.5px]"
                      >
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span className="truncate text-fg">{def.label}</span>
                          {isCustomized && (
                            <span
                              title="Customized"
                              className="h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
                            />
                          )}
                        </div>

                        <div className="flex shrink-0 items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() => startRecording(def.id)}
                            title={
                              isRecording
                                ? "Press new shortcut keys (Esc to cancel)"
                                : "Click to change shortcut"
                            }
                            className={`flex min-w-[116px] items-center justify-center gap-1.5 rounded-[4px] border px-2.5 py-1.5 text-[12.5px] transition ${
                              isRecording
                                ? "border-accent bg-accent-soft text-accent-text"
                                : "border-line-strong bg-surface text-fg hover:border-accent/60 hover:bg-surface-hover"
                            }`}
                          >
                            {isRecording ? (
                              <span className="font-mono text-[12px]">
                                Press keys...
                              </span>
                            ) : tokens.length > 0 ? (
                              tokens.map((token, idx) => (
                                <kbd
                                  key={`${def.id}-${idx}`}
                                  className="font-mono text-[12.5px] font-medium leading-none tracking-[0.04em]"
                                >
                                  {token}
                                </kbd>
                              ))
                            ) : (
                              <span className="text-[11.5px] italic text-fg-muted">
                                Unassigned
                              </span>
                            )}
                          </button>

                          <button
                            type="button"
                            disabled={effective === null}
                            onClick={() => {
                              setRecordingActionId(null);
                              setRecordingError(null);
                              setPending(null);
                              setKeybinding(def.id, null);
                            }}
                            title="Disable shortcut"
                            className="flex h-7 w-7 items-center justify-center rounded-[3px] text-fg-muted transition hover:bg-surface-hover hover:text-fg disabled:pointer-events-none disabled:opacity-25"
                          >
                            <Ban className="h-3.5 w-3.5" />
                          </button>

                          <button
                            type="button"
                            disabled={!isCustomized}
                            onClick={() => {
                              setRecordingActionId(null);
                              setRecordingError(null);
                              setPending(null);
                              resetKeybinding(def.id);
                            }}
                            title="Reset to default"
                            className="flex h-7 w-7 items-center justify-center rounded-[3px] text-fg-muted transition hover:bg-surface-hover hover:text-fg disabled:pointer-events-none disabled:opacity-25"
                          >
                            <RotateCcw className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>
                    );
                  })}

                  {section.includeSelectTabRange && (
                    <div className="flex items-center justify-between gap-3 px-3 py-2 text-[12.5px]">
                      <span className="truncate text-fg">
                        Switch to Tab 1–9
                      </span>
                      <div className="flex shrink-0 items-center gap-1.5 pr-[68px]">
                        <span
                          title="Built-in tab index shortcut"
                          className="flex min-w-[116px] items-center justify-center gap-1.5 rounded-[4px] border border-line bg-surface/60 px-2.5 py-1.5 text-fg-secondary"
                        >
                          {selectTabTokens.map((token, idx) => (
                            <kbd
                              key={`select-tab-${idx}`}
                              className="font-mono text-[12.5px] font-medium leading-none tracking-[0.04em]"
                            >
                              {token}
                            </kbd>
                          ))}
                        </span>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            ))
          )}
        </div>

        {/* Shortcut hints preference */}
        <label className="flex cursor-pointer items-start gap-2.5 rounded-[4px] border border-line-subtle bg-input/60 px-3 py-2 transition hover:border-line">
          <input
            type="checkbox"
            checked={shortcutHints}
            onChange={(e) => setShortcutHints(e.target.checked)}
            className="mt-0.5 rounded-[2px] border-line bg-surface accent-accent"
          />
          <div className="min-w-0">
            <div className="text-[12px] font-medium text-fg">
              Show shortcut hints when clicking UI actions
            </div>
            <div className="mt-0.5 text-[11px] leading-snug text-fg-muted">
              Briefly displays the keyboard shortcut in the Status Bar when you
              click a button or switch workspaces with the mouse.
            </div>
          </div>
        </label>

        <div className="flex items-center justify-between pt-0.5">
          <span className="text-[11px] text-fg-muted">
            Click a shortcut to rebind &middot; Press Esc to cancel recording
          </span>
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
