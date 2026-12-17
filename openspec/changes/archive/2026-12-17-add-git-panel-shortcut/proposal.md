# Proposal

## Why

Users switching frequently between terminal sessions and the Git (Source Control) panel currently have to reach for the mouse to click one of the Git buttons, unlike every other core navigation action in Orca Lite (`⌘B`, `⌘P`, `⌘T`, `⌘W`, `⌘O`). Adding a dedicated keyboard shortcut (`⌘⇧G`) and surfacing it discreetly in the Tab Bar makes Source Control immediately keyboard-accessible and discoverable without cluttering the interface.

## What Changes

- Add a global `⌘⇧G` keyboard shortcut (`toggleGitPanel`) to open and close the Git (Source Control) panel for the active Git workspace, reusing the existing toggle and refresh flow.
- Display a discreet, always-visible `⌘⇧G` shortcut hint inside the branch pill button on the right side of the Tab Bar, matching the muted monospace style of `⌘P` in the Title Bar.
- Update button tooltips (`title`) on all Git panel triggers (`TabBar`, `ActivityBar`, `TitleBar`, `StatusBar`) and the `GitPanel` close button to include `(⌘⇧G)`.
- Add `"Toggle Source Control"` (`⌘ ⇧ G`) to the Keyboard Shortcuts reference in `EmptyState`.

### Out of Scope

- Custom/remappable keybindings or a keyboard shortcut settings UI.
- Changing how `Escape` or `⌘W` behaves while the Git panel is open.
- Adding a global shortcut cheatsheet popover, command palette, or non-macOS modifier badge formatting beyond existing app conventions.
- Changes to Rust backend commands, Git subprocess behavior, or persisted state schema.

## Capabilities

### New Capabilities

- `git-panel-shortcut`: Keyboard shortcut (`⌘⇧G`) for toggling the Git (Source Control) panel and discreet UI discoverability hints across the workbench.

### Modified Capabilities

<!-- None — no existing specs are modified. -->

## Impact

- **Frontend shortcut registry & handler**: `src/lib/shortcuts.ts`, `src/App.tsx`.
- **Frontend UI hints & tooltips**: `src/components/TabBar.tsx`, `src/components/ActivityBar.tsx`, `src/components/TitleBar.tsx`, `src/components/StatusBar.tsx`, `src/components/GitPanel.tsx`, `src/components/EmptyState.tsx`.
- **Backend / persistence / dependencies**: None.
