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
      title={`Emoji do Projeto — ${project.name}`}
      icon={<Smile className="h-4 w-4 text-sky-400" />}
      onClose={onClose}
    >
      <div className="space-y-4">
        <form onSubmit={handleSubmit} className="space-y-1.5">
          <label className="block text-xs font-medium text-zinc-300">
            Mais emojis
          </label>
          <div className="flex items-center gap-2">
            <input
              ref={inputRef}
              autoFocus
              type="text"
              value={customInput}
              onChange={handleInputChange}
              placeholder="Escolha ou cole um emoji..."
              className="min-w-0 flex-1 rounded-lg border border-zinc-700 bg-[#0b0e13] px-3 py-2 text-xs text-zinc-100 outline-none focus:border-sky-500"
            />
            <button
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={handleOpenNativePicker}
              title="Abrir seletor de emojis do sistema (⌃⌘Espaço)"
              className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-sky-500/60 hover:bg-zinc-800 hover:text-zinc-100"
            >
              <SmilePlus className="h-3.5 w-3.5 text-amber-300" />
              Abrir seletor
            </button>
            <button
              type="submit"
              disabled={!previewEmoji}
              className="shrink-0 rounded-lg bg-sky-500 px-3 py-2 text-xs font-semibold text-slate-950 transition hover:bg-sky-400 disabled:cursor-not-allowed disabled:opacity-50"
            >
              Aplicar
            </button>
          </div>
        </form>

        <div>
          <div className="mb-2 text-xs font-medium text-zinc-400">
            Sugestões rápidas
          </div>
          <div className="grid grid-cols-8 gap-1.5">
            {PROJECT_EMOJI_PRESETS.map((emoji) => {
              const isSelected = project.emoji === emoji;
              return (
                <button
                  key={emoji}
                  type="button"
                  onClick={() => handlePickPreset(emoji)}
                  title={`Usar ${emoji}`}
                  className={`flex h-9 items-center justify-center rounded-lg text-base transition ${
                    isSelected
                      ? "bg-sky-500/20 ring-1 ring-inset ring-sky-500/60"
                      : "bg-[#0b0e13] hover:bg-zinc-800"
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
              className="inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-red-300 transition hover:bg-red-500/15"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Remover emoji
            </button>
          ) : (
            <span />
          )}

          <button
            type="button"
            onClick={onClose}
            className="rounded-lg px-3 py-1.5 text-xs font-medium text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
          >
            Fechar
          </button>
        </div>
      </div>
    </Modal>
  );
}
