import {
  useCallback,
  useEffect,
  useRef,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from "react";

interface UseHorizontalResizeOptions {
  targetRef: RefObject<HTMLElement | null>;
  /** "right" = dragging handle on the right edge (e.g. left sidebar); "left" = left edge (right panel). */
  edge: "left" | "right";
  clampWidth: (rawWidth: number) => number;
  onCommit: (finalWidth: number) => void;
}

/**
 * Pointer-capture horizontal drag resize that mutates `targetRef.current.style.width`
 * directly inside requestAnimationFrame (zero React re-renders during drag) and
 * commits the final width once on pointer release.
 */
export function useHorizontalResize({
  targetRef,
  edge,
  clampWidth,
  onCommit,
}: UseHorizontalResizeOptions) {
  const clampRef = useRef(clampWidth);
  clampRef.current = clampWidth;
  const commitRef = useRef(onCommit);
  commitRef.current = onCommit;

  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startWidth: number;
    latestWidth: number;
    rafId: number | null;
  } | null>(null);

  useEffect(() => {
    return () => {
      const drag = dragRef.current;
      if (!drag) return;
      if (drag.rafId !== null) window.cancelAnimationFrame(drag.rafId);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      dragRef.current = null;
    };
  }, []);

  const onPointerDown = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      const target = targetRef.current;
      if (!target) return;

      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);

      const startWidth = Math.round(target.getBoundingClientRect().width);
      dragRef.current = {
        pointerId: e.pointerId,
        startX: e.clientX,
        startWidth,
        latestWidth: startWidth,
        rafId: null,
      };

      document.body.style.cursor = "col-resize";
      document.body.style.userSelect = "none";
    },
    [targetRef],
  );

  const onPointerMove = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      const drag = dragRef.current;
      if (!drag || drag.pointerId !== e.pointerId) return;

      const delta = edge === "right" ? e.clientX - drag.startX : drag.startX - e.clientX;
      drag.latestWidth = Math.round(clampRef.current(drag.startWidth + delta));

      if (drag.rafId === null) {
        drag.rafId = window.requestAnimationFrame(() => {
          drag.rafId = null;
          if (targetRef.current) {
            targetRef.current.style.width = `${drag.latestWidth}px`;
          }
        });
      }
    },
    [edge, targetRef],
  );

  const finishDrag = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      const drag = dragRef.current;
      if (!drag || drag.pointerId !== e.pointerId) return;

      if (drag.rafId !== null) {
        window.cancelAnimationFrame(drag.rafId);
      }
      if (targetRef.current) {
        targetRef.current.style.width = `${drag.latestWidth}px`;
      }
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }

      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      dragRef.current = null;
      commitRef.current(drag.latestWidth);
    },
    [targetRef],
  );

  return {
    onPointerDown,
    onPointerMove,
    onPointerUp: finishDrag,
    onPointerCancel: finishDrag,
  };
}
