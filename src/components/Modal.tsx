import { useEffect, useRef, type ReactNode } from "react";
import { X } from "lucide-react";

interface ModalProps {
  title: string;
  icon: ReactNode;
  error?: string | null;
  maxWidthClass?: string;
  onClose: () => void;
  children: ReactNode;
}

export function Modal({
  title,
  icon,
  error,
  maxWidthClass = "max-w-md",
  onClose,
  children,
}: ModalProps) {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        onCloseRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4"
      onClick={onClose}
    >
      <div
        className={`w-full ${maxWidthClass} rounded-[6px] border border-line bg-surface shadow-2xl`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between rounded-t-[5px] border-b border-line-subtle bg-header px-4 py-2.5">
          <div className="flex items-center gap-2">
            {icon}
            <h2 className="text-[13px] font-medium text-fg">{title}</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-[3px] p-1 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="p-4">
          {children}

          {error && (
            <div className="mt-3 rounded-[3px] border border-red-500/35 bg-danger-soft px-3 py-2 text-xs text-danger-text">
              {error}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
