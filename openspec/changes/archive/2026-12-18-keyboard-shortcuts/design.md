# Design

## Context

See `proposal.md` for motivation and `specs/` for behavioral requirements. Today `src/lib/shortcuts.ts` matches only `e.metaKey` (`Cmd`) with hardcoded checks, ~10 React components embed literal `⌘...` strings, and `src/lib/terminalSessions.ts` contains a standalone `IS_MAC` check. `App.tsx` intercepts shortcuts once in a capture-phase `window` `keydown` listener guarded by `modalOpenRef` and non-terminal form-control detection.

## Goals / Non-Goals

**Goals:**
- Make `src/lib/shortcuts.ts` the single source of truth for platform detection, canonical shortcut serialization, event matching, validation, and human-readable formatting.
- Support macOS, Windows, and Linux defaults that never collide with common terminal control sequences (`Ctrl+W/T/B/P/O/C`).
- Enable Explorer worktree and project navigation with session-scoped per-project workspace memory and minimal sidebar auto-scroll.
- Deliver a low-noise, zero-overlap click-triggered shortcut hint in `StatusBar` without re-rendering unrelated components.
- Allow viewing, searching, recording, disabling, and resetting shortcuts in a single modal backed by `PersistedState`.

**Non-Goals:**
- Multi-keystroke chords (`⌘K ⌘S`), per-tab index rebinding (`1..9`), or remapping xterm-internal copy/paste/clear keys.
- Adding a keybinding file watcher or external JSON editor.

## Decisions

### 1. Canonical platform-explicit shortcut string format
- **Choice**: Serialize bindings as canonical strings in `PersistedState.keybindings`, e.g., `"Meta+T"`, `"Meta+Shift+G"`, `"Meta+Alt+ArrowUp"`, `"Ctrl+Shift+T"`, `"Ctrl+Alt+ArrowDown"`, `"Ctrl+Equal"`, `"Ctrl+Minus"`, `"Ctrl+Digit0"`, `"Meta+Slash"`, with `null` representing an explicitly disabled binding.
- **Rationale**: Explicit modifier names (`Meta`, `Ctrl`, `Alt`, `Shift`) avoid ambiguity when recording arbitrary keys on macOS (where `Cmd` and `Ctrl` are both valid modifiers) and serialize cleanly as JSON `HashMap<String, Option<String>>` in Rust without custom serde enums. Using normalized `KeyboardEvent.code`-backed key tokens for punctuation/digits (`Equal`, `Minus`, `Digit0`, `BracketLeft`, `BracketRight`, `Slash`) ensures `Shift` combinations work reliably across US and international/ABNT2 keyboard layouts.
- **Alternative considered**: Abstract `"Mod"` token (`Mod+T`) — breaks down because macOS `Cmd+T` maps to `Ctrl+Shift+T` (not `Ctrl+T`) on Windows/Linux due to terminal collisions, so per-platform defaults are genuinely distinct rather than a 1:1 `Meta`↔`Ctrl` swap.

### 2. Platform detection shared across `shortcuts.ts` and `terminalSessions.ts`
- **Choice**: Export `IS_MAC` from `src/lib/shortcuts.ts` (or a tiny shared `platform.ts` helper re-exported there) using `/Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent)` and reuse it in `terminalSessions.ts`.
- **Rationale**: Single source of truth for OS key conventions across both global shortcuts and terminal-local keys.

### 3. Explorer navigation state and per-project workspace memory
- **Choice**: Track `lastWorkspaceByProjectId: Record<string, string>` purely in memory inside `useAppStore` (updated inside `selectWorkspace`, `createWorktree`, and fallback paths; cleaned up on project/worktree removal). Add two store actions:
  - `cycleProjectWorktree(delta: -1 | 1)`: resolves the active project and its ordered worktrees (`[project.path, ...extraWorktrees]`), wraps around, auto-expands the project if collapsed, and activates the target workspace.
  - `cycleVisibleProject(delta: -1 | 1)`: computes `visibleProjects` using the same `projectFilterIds` predicate as `Sidebar`, wraps around, and activates `lastWorkspaceByProjectId[target.id]` if still valid in that project's worktrees, otherwise `target.path`.
- **Sidebar auto-scroll**: Tag active project/worktree rows in `Sidebar.tsx` with `data-workspace-row={path}` (or a ref on the active row) and run a lightweight `useEffect` on `activeWorkspacePath` inside `Sidebar` that calls `el.scrollIntoView({ block: "nearest" })`.
- **Git panel coherence**: In `App.tsx`, keep `gitPanelOpen` open when switching to a workspace that is a Git repo and automatically close it when the active workspace becomes non-Git (via a reactive check or inside the navigation handler).
- **Rationale**: Keeps navigation logic in the store, guarantees filter parity with `Sidebar`, and avoids persisting ephemeral per-project navigation history to disk.

### 4. Isolated Status Bar shortcut hint (no terminal overlap)
- **Choice**: Add an ephemeral `shortcutHint: { label: string; keys: string; id: number } | null` field + `showShortcutHint(actionId)` action on `useAppStore` (managed with a single replaceable `window.setTimeout` of `2200ms`, mirroring `showToast`). Render it inside a dedicated `memo`-wrapped `StatusBarShortcutHint` subcomponent in `StatusBar.tsx` that subscribes only to `s.shortcutHint`.
- **Click trigger discipline**: Call `showShortcutHint(actionId)` directly inside UI click handlers (never inside store actions or the global `keydown` handler) so keyboard invocations never trigger hints. For Explorer clicks in `Sidebar`, emit `"worktreeNav"` (displaying the combined worktree pair, e.g. `⌘⌥↑ / ↓`) when clicking a different worktree of the same project, and `"projectNav"` (`⌘⇧↑ / ↓`) when clicking a different project when >1 project is visible.
- **Rationale**: Rendering in the `StatusBar` guarantees the bottom terminal prompt line is never obscured and keeps error/status `Toast` notifications separate.

### 5. ShortcutsModal recording & validation rules
- **Choice**: Build `src/components/ShortcutsModal.tsx` using the existing `Modal` shell (expanding max width slightly via an optional `maxWidthClass` prop on `Modal` if needed). When recording an action:
  - Attach a capture-phase `keydown` listener inside the modal (global shortcuts are already suspended via `modalOpenRef.current`).
  - Ignore bare modifier presses (`Shift`, `Control`, `Alt`, `Meta`).
  - `Escape` cancels recording and calls `e.preventDefault(); e.stopPropagation()` so `Modal`'s `Escape` close handler does not dismiss the modal.
  - Validate: (1) require at least one of `Meta`, `Ctrl`, or `Alt`; (2) detect conflict against all other effective bindings and offer an inline `"Replace"` / `"Cancel"` confirmation; (3) show an inline caution banner for high-risk keys (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, `Meta+Q`, `Meta+C`, `Meta+V`, `Meta+X`) while still letting the user intentionally confirm or pick another key.
- **Persistence**: Store `keybindings?: Record<string, string | null>` (only entries differing from platform defaults) and `shortcutHints?: boolean` (omitted when `true`) in `PersistedState` (`src/types.ts`, `src-tauri/src/store.rs`, `src/store/useAppStore.ts`).

## Performance & Invariants Impact

- **RAM / CPU**: Negligible. Shortcut matching checks ~15 entries only on `keydown` events with modifiers. `lastWorkspaceByProjectId` stores at most one string per project. Click hints use a single replaceable timer when the user clicks a button (zero idle timers).
- **GPU VRAM / Terminal**: Zero impact. `TerminalSessionManager`, single active `<TerminalViewport>`, single WebGL context, and binary PTY streaming remain untouched.
- **DOM nodes**: One lightweight conditional span in `StatusBar` (only mounted for 2.2s after a click), one button in `ActivityBar`, and `ShortcutsModal` mounted only while open.
- **IPC overhead**: Zero additional IPC calls at steady state; `state.json` is written only when the user edits keybindings or toggles `shortcutHints`, through the single serialized `useAppStore.subscribe` queue.
- **AGENTS.md invariants**: Strengthens the single-source-of-truth invariant for `src/lib/shortcuts.ts` and preserves narrow Zustand selectors (`StatusBarShortcutHint`, `Sidebar`, `TabBar`) so hint updates never re-render `App`, `Sidebar`, `TabBar`, or `TerminalViewport`.

## Risks / Trade-offs

- **OS/Desktop WM conflicts on Linux (`Ctrl+Alt+Up/Down`)**: Some Linux window managers bind `Ctrl+Alt+Arrows` to workspace switching → Configurable bindings in `ShortcutsModal` let affected Linux users rebind in seconds.
- **Layout-dependent `Shift` keys (`Ctrl+Shift+/` or `Cmd+Shift+[`)**: Non-US keyboards (e.g., ABNT2) map `/` and `[` to different physical keys → Match using `e.code` for standard punctuation keys with a fallback to normalized `e.key` when the user records a layout-specific key, so both defaults and custom recordings work cleanly on ABNT2 and US layouts.
- **Stale `keybindings` entries in `state.json`**: Future releases may rename or remove actions → Ignore unknown action IDs and malformed chord strings on hydration rather than failing state load.
