import { useAppStore } from "../store/useAppStore";

export function Toast() {
  const toast = useAppStore((s) => s.toast);
  if (!toast) return null;

  return (
    <div className="pointer-events-none absolute bottom-4 right-4 z-40 rounded-lg border border-line bg-surface/95 px-3.5 py-2 text-xs text-fg shadow-xl">
      {toast}
    </div>
  );
}
