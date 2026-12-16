import { Info } from "lucide-react";
import { useAppStore } from "../store/useAppStore";

export function Toast() {
  const toast = useAppStore((s) => s.toast);
  if (!toast) return null;

  return (
    <div className="pointer-events-none absolute right-3 bottom-3 z-40 flex max-w-sm items-center gap-2 rounded-[4px] border border-line bg-surface px-3 py-2 text-[12px] text-fg shadow-2xl">
      <Info className="h-3.5 w-3.5 shrink-0 text-accent-icon" />
      <span className="leading-snug">{toast}</span>
    </div>
  );
}
