import { useRef, useState } from "react";
import { Smile, SmilePlus, Trash2 } from "lucide-react";
import {
  extractFirstGrapheme,
  PROJECT_EMOJI_PRESETS,
  splitGraphemes,
} from "../lib/emoji";
import { openNativeEmojiPicker } from "../lib/tauri";
import type { Project } from "../types";
import { Modal } from "./Modal";

interface ProjectEmojiModalProps {
  project: Project;
  onClose: () => void;
  onSelect: (emoji: string | null) => void;
}

export function ProjectEmojiModal({
  project,
  onClose,
  onSelect,
}: ProjectEmojiModalProps) {
  const [customInput, setCustomInput] = useState(project.emoji ?? "");
  const inputRef = useRef<HTMLInputElement>(null);
  const previewEmoji = extractFirstGrapheme(customInput);

  const handleInputChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const raw = e.target.value;
    if (e.nativeEvent instanceof InputEvent && e.nativeEvent.isComposing) {
      setCustomInput(raw);
      return;
    }

    const graphemes = splitGraphemes(raw);
    if (graphemes.length === 0) {
      setCustomInput("");
      return;
    }

    if (graphemes.length > 1 && customInput && raw.startsWith(customInput)) {
      setCustomInput(graphemes[graphemes.length - 1]);
      return;
    }

    setCustomInput(graphemes[0]);
  };

  const handleOpenNativePicker = () => {
    const input = inputRef.current;
    if (input) {
      input.focus();
      input.select();
    }
    void openNativeEmojiPicker().catch((err) => {
      console.error("Failed to open native emoji picker:", err);
    });
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!previewEmoji) return;
    onSelect(previewEmoji);
    onClose();
  };

  const handlePickPreset = (emoji: string) => {
    onSelect(emoji);
    onClose();
  };

  const handleRemove = () => {
    onSelect(null);
    onClose();
  };

  return (
    <Modal
      title={`Project Emoji — ${project.name}`}
      icon={<Smile className="h-4 w-4 text-accent-icon" />}
      onClose={onClose}
    >
      <div className="space-y-4">
        <form onSubmit={handleSubmit} className="space-y-1.5">
          <label className="block text-xs font-medium text-fg-secondary">
            More emojis
          </label>
          <div className="flex items-center gap-2">
            <input
              ref={inputRef}
              autoFocus
              type="text"
              value={customInput}
              onChange={handleInputChange}
              placeholder="Pick or paste an emoji..."
              className="min-w-0 flex-1 rounded-[2px] border border-line bg-input px-2.5 py-1.5 text-xs text-fg outline-none focus:border-accent"
            />
            <button
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={handleOpenNativePicker}
              title="Open system emoji picker (⌃⌘Space)"
              className="inline-flex shrink-0 items-center gap-1.5 rounded-[2px] border border-line bg-surface px-2.5 py-1.5 text-xs font-medium text-fg-secondary transition hover:border-line-strong hover:bg-surface-hover hover:text-fg"
            >
              <SmilePlus className="h-3.5 w-3.5 text-amber-500" />
              Open picker
            </button>
            <button
              type="submit"
              disabled={!previewEmoji}
              className="shrink-0 rounded-[2px] bg-accent px-3 py-1.5 text-xs font-medium text-accent-fg transition hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
            >
              Apply
            </button>
          </div>
        </form>

        <div>
          <div className="mb-2 text-xs font-medium text-fg-muted">
            Quick picks
          </div>
          <div className="grid grid-cols-8 gap-1.5">
            {PROJECT_EMOJI_PRESETS.map((emoji) => {
              const isSelected = project.emoji === emoji;
              return (
                <button
                  key={emoji}
                  type="button"
                  onClick={() => handlePickPreset(emoji)}
                  title={`Use ${emoji}`}
                  className={`flex h-9 items-center justify-center rounded-[3px] text-base transition ${
                    isSelected
                      ? "bg-accent-soft ring-1 ring-inset ring-accent"
                      : "bg-input/60 hover:bg-surface-hover"
                  }`}
                >
                  {emoji}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex items-center justify-between pt-1">
          {project.emoji ? (
            <button
              type="button"
              onClick={handleRemove}
              className="inline-flex items-center gap-1.5 rounded-[2px] px-2.5 py-1.5 text-xs font-medium text-danger-text transition hover:bg-danger-soft"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Remove emoji
            </button>
          ) : (
            <span />
          )}

          <button
            type="button"
            onClick={onClose}
            className="rounded-[2px] border border-line bg-surface px-3 py-1.5 text-xs font-medium text-fg transition hover:bg-surface-hover"
          >
            Close
          </button>
        </div>
      </div>
    </Modal>
  );
}
