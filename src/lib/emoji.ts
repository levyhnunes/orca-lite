export const PROJECT_EMOJI_PRESETS = [
  "🚀",
  "🔥",
  "⚡",
  "✨",
  "💻",
  "🛠️",
  "⚙️",
  "🧪",
  "📦",
  "🐳",
  "🦀",
  "🐍",
  "🌐",
  "📱",
  "🎨",
  "🤖",
  "🧠",
  "📡",
  "🗄️",
  "🔒",
  "🎯",
  "🧩",
  "🏗️",
  "📚",
  "📝",
  "💼",
  "🏠",
  "🌿",
  "🌱",
  "🌊",
  "☀️",
  "🌙",
  "💎",
  "🦊",
  "🐙",
  "🐋",
  "🦉",
  "🐝",
  "☕",
  "🎮",
  "🎵",
  "🚩",
  "📌",
  "🟣",
  "🔵",
  "🟢",
  "🟡",
  "🔴",
] as const;

const graphemeSegmenter =
  typeof Intl !== "undefined" && "Segmenter" in Intl
    ? new Intl.Segmenter("en", { granularity: "grapheme" })
    : null;

export function splitGraphemes(input: string): string[] {
  const trimmed = input.trim();
  if (!trimmed) return [];

  if (graphemeSegmenter) {
    const segments: string[] = [];
    for (const { segment } of graphemeSegmenter.segment(trimmed)) {
      segments.push(segment);
    }
    return segments;
  }

  return Array.from(trimmed);
}

export function extractFirstGrapheme(input: string): string | null {
  return splitGraphemes(input)[0] ?? null;
}
