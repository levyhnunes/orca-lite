import { memo } from "react";
import { PanelLeft } from "lucide-react";
import { useAppStore } from "../store/useAppStore";

interface SidebarToggleButtonProps {
  collapsed: boolean;
}

export const SidebarToggleButton = memo(function SidebarToggleButton({
  collapsed,
}: SidebarToggleButtonProps) {
  return (
    <button
      type="button"
      onClick={() => useAppStore.getState().toggleSidebar()}
      title={collapsed ? "Mostrar sidebar (⌘B)" : "Ocultar sidebar (⌘B)"}
      className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-fg-muted transition hover:bg-surface-hover hover:text-fg"
    >
      <PanelLeft className="h-3.5 w-3.5" />
    </button>
  );
});
