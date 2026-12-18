# Proposal

## Why

The Explorer sidebar currently renders project and worktree rows at a single tight height (`24px` rows with no vertical gap between project blocks). While this compact density maximizes information on screen, users working across several projects and worktrees can benefit from an optional spaced ("comfortable") layout for easier visual scanning and click targeting without sacrificing terminal viewport height.

## What Changes

- Introduce a `sidebarDensity` preference supporting `"compact"` (default, preserving the exact current layout) and `"comfortable"` (taller project/worktree rows, slightly larger text/gaps, and subtle separation between project groups).
- Add a one-click density toggle button in the Explorer header (`Sidebar.tsx`) alongside existing filter and open-folder controls.
- Mirror the Compact / Comfortable density selector inside the Appearance modal (`ThemeModal.tsx`).
- Persist `sidebarDensity` in `state.json` through the existing reactive persistence pipeline (`useAppStore.ts`, `types.ts`, `src-tauri/src/store.rs`), omitting the field when set to the default `"compact"` value.

## Out of Scope

- Changing spacing or heights of workbench chrome outside the Explorer sidebar (`TitleBar`, `TabBar`, `ActivityBar`, `StatusBar`, `GitPanel`, or terminal padding).
- Adding more than two density levels (e.g., extra-compact or custom pixel sliders).
- Keyboard shortcuts for toggling density.

## Capabilities

### New Capabilities
- `explorer-density`: Configurable compact vs. comfortable row spacing in the Explorer sidebar, with quick toggle, appearance modal selector, and state persistence.

### Modified Capabilities
- None.

## Impact

- **Frontend**: `src/types.ts`, `src/store/useAppStore.ts`, `src/components/Sidebar.tsx`, `src/components/ThemeModal.tsx`.
- **Backend**: `src-tauri/src/store.rs` (optional `sidebar_density` field on `PersistedState` + unit test coverage).
- **Runtime footprint**: Zero extra DOM nodes, timers, or IPC calls; only conditional layout classes on existing sidebar rows and one persisted preference field.
