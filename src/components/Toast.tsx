import { useAppStore } from "../store/useAppStore";

export function Toast() {
  const toast = useAppStore((s) => s.toast);
  if (!toast) return null;

  return (
    <div className="pointer-events-none absolute bottom-4 right-4 z-40 rounded-lg border border-zinc-700/80 bg-[#151a24]/95 px-3.5 py-2 text-xs text-zinc-200 shadow-xl">
      {toast}
    </div>
  );
}
