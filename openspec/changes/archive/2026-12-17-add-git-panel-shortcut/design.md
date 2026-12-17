# Design

## Context

See `proposal.md` for motivation and scope, and `specs/git-panel-shortcut/spec.md` for behavioral requirements.

Global keyboard shortcuts in Orca Lite are defined in a single pure matcher (`src/lib/shortcuts.ts`) and handled in a single capture-phase `window` `keydown` listener in `src/App.tsx`. That listener already blocks shortcuts when a modal is open (`modalOpenRef.current`) or when focus is inside a non-terminal form control (`INPUT`/`TEXTAREA`/`SELECT` not under `.xterm`).

The Git panel state (`gitPanelOpen`) and its toggle handler (`handleToggleGitPanel`, which guards on `isGitRepo` and refreshes repository Git status when opening) already live in `src/App.tsx` and are passed to `TitleBar`, `ActivityBar`, `TabBar`, and `StatusBar`. The Title Bar's `ProjectFilterMenu` establishes the existing UI pattern for a discreet inline shortcut hint (`hidden shrink-0 font-mono text-[10px] text-fg-muted/80 sm:inline` displaying `⌘P`).

## Goals / Non-Goals

**Goals:**
- Route `⌘⇧G` through the existing single shortcut matcher and capture-phase listener with zero duplicate key handling.
- Reuse `handleToggleGitPanel` so keyboard toggling and mouse clicks share identical guard and refresh behavior.
- Surface the `⌘⇧G` hint discreetly in `TabBar` while keeping tooltips and `EmptyState` consistent.

**Non-Goals:**
- Adding new React state, Zustand store fields, timers, or extra event listeners.
- Modifying `TerminalSessionManager`, `GitPanel` internal behavior, or Rust commands.

## Decisions

### 1. Shortcut binding: `⌘⇧G` matched in `src/lib/shortcuts.ts`
- **Choice**: Add `{ type: "toggleGitPanel" }` to `GlobalShortcut` and match `e.metaKey && e.shiftKey && !e.ctrlKey && !e.altKey` with `key === "g"` inside the existing `if (e.shiftKey)` branch in `matchGlobalShortcut`.
- **Rationale**: Mirrors VS Code / Cursor muscle memory for Source Control and avoids conflicting with a future terminal find-next (`⌘G`) shortcut. Matching `key === "g"` (normalized via `e.key.toLowerCase()`) stays consistent with `o`, `p`, `b`, `t`, `w` and respects non-QWERTY layouts.
- **Alternatives considered**: `⌘G` (shorter, but reserves the standard find-next key); `⌃⇧G` (less consistent with Orca Lite's `⌘`-based shortcut set in `shortcuts.ts`).

### 2. Handler wiring in `src/App.tsx` via ref
- **Choice**: Keep a ref (`toggleGitPanelRef` synced with `handleToggleGitPanel`, or ref holding `{ isGitRepo, toggle }`) consumed inside the existing capture-phase `keydown` `useEffect`, only calling `preventDefault()`/`stopPropagation()` and invoking `handleToggleGitPanel()` when `activeWorkspacePath` is set and `isGitRepo` is true.
- **Rationale**: Avoids tearing down and re-registering the `window` `keydown` listener every time `activeProjectId` or `isGitRepo` changes, while preserving the existing pattern used by `openProjectFilter` and `closeTab` (only intercepting the event when the action is applicable).
- **Alternatives considered**: Adding `handleToggleGitPanel` directly to the `useEffect` dependency array (simpler, but re-binds the global window listener on workspace switches).

### 3. Discreet inline hint placement & styling in `src/components/TabBar.tsx`
- **Choice**: Render `<span className="hidden shrink-0 font-mono text-[10px] ... sm:inline">⌘⇧G</span>` inside the right-side Git branch pill in `TabBar`, increasing the button's `max-w` from `180px` to `220px` and switching the hint color to `text-accent-text/70` when `gitPanelOpen` is true (vs `text-fg-muted/80` when inactive).
- **Rationale**: Places the hint directly in the Tab Bar where users switch between terminals and Git, reuses the exact visual language of `⌘P` in `ProjectFilterMenu`, hides gracefully on narrow windows (`sm:inline`), and prevents the added hint from shrinking visible branch names.
- **Alternatives considered**: Placing the inline hint in `StatusBar` (less visible during tab switching) or as a badge on `ActivityBar` (too cramped inside a `48px` icon rail).

### 4. Performance & Architecture Invariants Impact
- **RAM / CPU / GPU VRAM**: Negligible (zero new listeners, timers, subscriptions, or caches). Opening/closing the Git panel via `⌘⇧G` flows through the existing `setGitPanelOpen` path, which unmounts/remounts the single `<TerminalViewport>` and disposes/re-attaches the single `WebglAddon` as before.
- **DOM nodes**: +1 static `<span>` node inside the single Tab Bar branch button (only when `isGitRepo && branchName`) and +1 static row in `EmptyState` when no workspace is open.
- **IPC overhead**: Zero additional IPC calls; opening refreshes Git status only once via the existing `handleToggleGitPanel` call.
- **AGENTS.md invariants**: Preserved — shortcuts remain centralized in `src/lib/shortcuts.ts` and intercepted once in `src/App.tsx`, no xterm internals are touched, and memoized components (`TabBar`, `ActivityBar`, `TitleBar`, `StatusBar`, `GitPanel`) receive no new unstable props.

## Risks / Trade-offs

- **Slightly wider branch pill in `TabBar`** → Bumping `max-w` from `180px` to `220px` and hiding the hint below the `sm` breakpoint prevents branch-name crowding on narrow windows.
- **Empty Git repository with no initial commit (`isGitRepo === true`, `branchName === null`)** → The `TabBar` pill is not shown when `branchName` is null, so the inline hint won't appear there, but `⌘⇧G` still works and tooltips on `ActivityBar` / `TitleBar` still surface `(⌘⇧G)`.
