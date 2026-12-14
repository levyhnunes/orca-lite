export type DiffLineKind = "hunk" | "context" | "add" | "del" | "meta";

export interface DiffLine {
  kind: DiffLineKind;
  oldLine: number | null;
  newLine: number | null;
  content: string;
}

const HUNK_HEADER_RE = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)$/;

export function parseUnifiedDiff(raw: string): DiffLine[] {
  if (!raw) return [];

  const lines = raw.split("\n");
  const result: DiffLine[] = [];
  let inHunk = false;
  let oldNum = 0;
  let newNum = 0;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];

    if (line.startsWith("@@ ")) {
      const match = HUNK_HEADER_RE.exec(line);
      if (match) {
        oldNum = Number.parseInt(match[1], 10);
        newNum = Number.parseInt(match[2], 10);
        inHunk = true;
        result.push({
          kind: "hunk",
          oldLine: null,
          newLine: null,
          content: line,
        });
        continue;
      }
    }

    if (!inHunk) {
      continue;
    }

    if (line.startsWith("+")) {
      result.push({
        kind: "add",
        oldLine: null,
        newLine: newNum++,
        content: line.slice(1),
      });
    } else if (line.startsWith("-")) {
      result.push({
        kind: "del",
        oldLine: oldNum++,
        newLine: null,
        content: line.slice(1),
      });
    } else if (line.startsWith("\\")) {
      result.push({
        kind: "meta",
        oldLine: null,
        newLine: null,
        content: line,
      });
    } else if (line.startsWith(" ")) {
      result.push({
        kind: "context",
        oldLine: oldNum++,
        newLine: newNum++,
        content: line.slice(1),
      });
    } else if (line.startsWith("diff --git ")) {
      inHunk = false;
    }
  }

  return result;
}

export function splitFilePath(path: string): { dir: string; name: string } {
  const idx = path.lastIndexOf("/");
  if (idx === -1) {
    return { dir: "", name: path };
  }
  return {
    dir: path.slice(0, idx + 1),
    name: path.slice(idx + 1),
  };
}

const SHORT_DATE_FMT = new Intl.DateTimeFormat("pt-BR", {
  day: "2-digit",
  month: "short",
});

const SHORT_DATE_YEAR_FMT = new Intl.DateTimeFormat("pt-BR", {
  day: "2-digit",
  month: "short",
  year: "numeric",
});

const FULL_DATE_FMT = new Intl.DateTimeFormat("pt-BR", {
  dateStyle: "medium",
  timeStyle: "short",
});

export function formatRelativeTime(
  unixSeconds: number,
  nowMs = Date.now(),
): string {
  if (!unixSeconds) return "";
  const diffSec = Math.max(0, Math.floor(nowMs / 1000) - unixSeconds);

  if (diffSec < 60) return "agora";
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `há ${mins} min`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return hours === 1 ? "há 1 hora" : `há ${hours} horas`;
  const days = Math.floor(hours / 24);
  if (days === 1) return "ontem";
  if (days < 7) return `há ${days} dias`;
  const weeks = Math.floor(days / 7);
  if (weeks < 5) return weeks === 1 ? "há 1 semana" : `há ${weeks} semanas`;

  const date = new Date(unixSeconds * 1000);
  const nowDate = new Date(nowMs);
  if (date.getFullYear() === nowDate.getFullYear()) {
    return SHORT_DATE_FMT.format(date);
  }
  return SHORT_DATE_YEAR_FMT.format(date);
}

export function formatAbsoluteTime(unixSeconds: number): string {
  if (!unixSeconds) return "";
  return FULL_DATE_FMT.format(new Date(unixSeconds * 1000));
}
