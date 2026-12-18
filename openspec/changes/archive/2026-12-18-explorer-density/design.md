# Design

## Context

See `proposal.md` for motivation. The Explorer sidebar (`src/components/Sidebar.tsx`) currently hardcodes `h-[24px]` rows on `ProjectItem` and renders project blocks directly inside the scrollable container with `py-0.5`. Persisted UI preferences (`sidebarWidth`, `sidebarCollapsed`, `theme`, `terminalDefaultTheme`) live in `useAppStore` (`src/store/useAppStore.ts`), serialize via the single reactive `useAppStore.subscribe` queue, and deserialize in Rust via `PersistedState` (`src-tauri/src/store.rs`).

## Goals / Non-Goals

**Goals:**
- Provide an instant, zero-flicker toggle between `compact` and `comfortable` Explorer densities.
- Keep `ProjectItem` memoization and narrow Zustand subscriptions intact so density changes re-render only the sidebar (and Appearance modal when open).
- Keep `state.json` backwards compatible and minimal by omitting `sidebarDensity` when set to the default `"compact"`.

**Non-Goals:**
- Introducing a global CSS zoom or workbench-wide density system.
- Adding a separate settings modal for density.

## Decisions

### 1. Typed union `SidebarDensity = "compact" | "comfortable"` with validator on hydration
- **Choice**: Define `export type SidebarDensity = "compact" | "comfortable"` in `src/types.ts` and validate on hydration (falling back to `"compact"` for absent or unknown values). On the Rust side, store `sidebar_density: Option<String>` on `PersistedState` with `#[serde(default, skip_serializing_if = "Option::is_none")]`, matching `theme`.
- **Rationale**: Using a string union instead of a boolean (`sidebarSpacious: boolean`) keeps the schema self-documenting and extensible if another mode is ever needed, while `Option<String>` in Rust ensures forward compatibility with older or manually edited `state.json` files.
- **Alternative considered**: Boolean `comfortableSidebar` — simpler, but less clear in `state.json` and harder to name consistently across UI and store.

### 2. Pass `density` prop from `Sidebar` to `ProjectItem` using a static class lookup map
- **Choice**: Read `sidebarDensity` inside `Sidebar`'s existing `useShallow` selector and pass `isComfortable` (or `density`) to `ProjectItem`. Use a module-level constant object mapping density to Tailwind class strings (`projectRow`, `worktreeRow`, `newWorktreeRow`, `listContainer`).
- **Rationale**: Zero new store subscriptions per project item, zero runtime style objects, and Tailwind compiles every static class at build time. Preserves `ProjectItem` `React.memo` behavior cleanly.
- **Alternative considered**: CSS custom properties on `<aside data-density="comfortable">` — viable, though static Tailwind class maps keep row height, font size, and gap co-located with the component's existing classes in `Sidebar.tsx`.

### 3. Dual synchronized controls (Explorer header + Appearance modal)
- **Choice**: Add a compact icon button (`Rows3` for compact / `Rows2` for comfortable from `lucide-react`) in the Explorer header next to `ListFilter` and `FolderPlus`, and add a compact segmented `Compact` / `Comfortable` control inside `ThemeModal.tsx` (whose Activity Bar trigger is already titled `"Color Theme & Appearance"`).
- **Rationale**: Gives power users a 1-click toggle right where they notice spacing, while also making the setting discoverable for users browsing appearance options.

## Performance & Invariants Impact

- **RAM / CPU / GPU VRAM**: Negligible (one string field in Zustand state; no timers, observers, or extra allocations).
- **DOM nodes**: Zero additional DOM nodes per project/worktree row; only 1 header button in `Sidebar` and 1 compact selector block inside `ThemeModal` when open.
- **IPC overhead**: Zero additional IPC calls at steady state; toggling writes `state.json` via the existing serialized `useAppStore.subscribe` queue.
- **AGENTS.md invariants**: Fully preserved — `TerminalSessionManager`, single active `<TerminalViewport>`, single WebGL context, binary PTY channel, and single persistence pipeline remain untouched.

## Risks / Trade-offs

- **Indent guide alignment in comfortable mode**: `ProjectItem` draws a vertical tree indent guide (`left-[15px]`). Changing horizontal padding (`pl-2` / `pl-7`) could misalign the guide with the chevron → Keep horizontal padding identical (`pl-2` / `pl-7`) and adjust vertical height, font size, and gap so the indent guide stays pixel-aligned in both modes.
