# keyboard-shortcuts Specification

## Purpose

Provides a cross-platform global keyboard shortcut system with terminal-safe defaults on macOS, Windows, and Linux, a searchable modal for viewing and customizing keybindings, persistent override storage, and discreet click-triggered shortcut hints in the Status Bar.

## ADDED Requirements

### Requirement: Cross-platform global shortcut defaults
The system SHALL define platform-appropriate, terminal-safe default shortcuts for macOS and for Windows/Linux so global actions work without intercepting standard shell `Ctrl+<letter>` control keys on Windows and Linux.

#### Scenario: macOS default shortcuts use Command combinations
- **WHEN** the user runs the application on macOS with default keybindings
- **THEN** global shortcuts match `⌘T` (new tab), `⌘W` (close tab), `⌘⇧[` / `⌘⇧]` (previous/next tab), `⌘1`–`⌘9` (select tab), `⌘O` (open project folder), `⌘P` (filter projects), `⌘B` (toggle sidebar), `⌘⇧G` (toggle Source Control), `⌘+` / `⌘-` / `⌘0` (terminal zoom in/out/reset), `⌘⌥↑` / `⌘⌥↓` (previous/next worktree), `⌘⇧↑` / `⌘⇧↓` (previous/next project), and `⌘/` (open keyboard shortcuts)

#### Scenario: Windows and Linux default shortcuts avoid plain Ctrl-letter collisions
- **WHEN** the user runs the application on Windows or Linux with default keybindings
- **THEN** global shortcuts match `Ctrl+Shift+T` (new tab), `Ctrl+Shift+W` (close tab), `Ctrl+Shift+[` / `Ctrl+Shift+]` (previous/next tab), `Alt+1`–`Alt+9` (select tab), `Ctrl+Shift+O` (open project folder), `Ctrl+Shift+P` (filter projects), `Ctrl+Shift+B` (toggle sidebar), `Ctrl+Shift+G` (toggle Source Control), `Ctrl+` `+` / `Ctrl+-` / `Ctrl+0` (terminal zoom in/out/reset), `Ctrl+Alt+↑` / `Ctrl+Alt+↓` (previous/next worktree), `Ctrl+Shift+↑` / `Ctrl+Shift+↓` (previous/next project), and `Ctrl+Shift+/` (open keyboard shortcuts)
- **AND** plain `Ctrl+W`, `Ctrl+T`, `Ctrl+B`, `Ctrl+P`, `Ctrl+O`, and `Ctrl+C` continue to pass through to the active terminal

#### Scenario: Dynamic platform and override labels across UI
- **WHEN** tooltips, inline shortcut badges, or the Empty State shortcuts list render a shortcut label
- **THEN** they display the currently effective keybinding formatted for the active platform (using symbols like `⌘⇧T` on macOS and text tokens like `Ctrl+Shift+T` on Windows/Linux), or omit the shortcut suffix if the user disabled that binding

### Requirement: Keyboard Shortcuts modal for viewing and customizing bindings
The system SHALL provide a Keyboard Shortcuts modal accessible from the Activity Bar, the Empty State view, and the open-shortcuts keybinding (`⌘/` on macOS, `Ctrl+Shift+/` on Windows/Linux) where users can search, inspect, rebind, disable, and reset shortcuts.

#### Scenario: Browse and filter shortcuts by category
- **WHEN** the user opens the Keyboard Shortcuts modal
- **THEN** all available shortcuts are displayed grouped by category (`Navigation`, `Tabs`, `Workspace`, `View`) alongside a search input that filters entries by action label or keybinding, with `Switch to Tab 1–9` shown as a single grouped entry

#### Scenario: Record a custom keybinding
- **WHEN** the user clicks a configurable shortcut to record a new binding and presses a valid modified key combination
- **THEN** the new binding is saved immediately, takes effect globally once the modal closes, and updates all displayed labels across the interface

#### Scenario: Cancel recording with Escape
- **WHEN** the user is actively recording a keybinding and presses `Escape`
- **THEN** recording is cancelled without modifying the binding and the modal remains open

#### Scenario: Reject unmodified keys and warn on terminal-critical or conflicting bindings
- **WHEN** the user attempts to bind an unmodified printable/navigation key (without `Cmd`, `Ctrl`, or `Alt`)
- **THEN** the system rejects the key with an inline message explaining that a modifier key is required to preserve terminal typing

#### Scenario: Resolve conflict with another Orca Lite shortcut
- **WHEN** the user records a combination already assigned to another Orca Lite action
- **THEN** the modal displays the conflicting action and lets the user confirm replacing it (unassigning the previous owner) or cancel

#### Scenario: Warn on terminal-critical or OS-reserved combinations
- **WHEN** the user records a high-risk terminal or OS combination (such as `Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, or `⌘Q` / `⌘C` / `⌘V`)
- **THEN** the modal displays an inline warning before applying the binding

#### Scenario: Clear or reset individual and all bindings
- **WHEN** the user clears a shortcut binding, clicks reset on an individual shortcut, or clicks Reset All
- **THEN** clearing disables that shortcut (stored as unassigned), individual reset restores that action's platform default, and Reset All restores every action to its platform default

### Requirement: Discreet click-triggered shortcut hints in the Status Bar
The system SHALL show a brief, non-intrusive shortcut hint in the Status Bar whenever the user activates a shortcut-backed action via pointer click, unless shortcut hints are disabled or the action has no active binding.

#### Scenario: Clicking a toolbar or panel button with an active shortcut
- **WHEN** shortcut hints are enabled and the user clicks a UI control that maps to an action with an active shortcut (such as New Tab, Close Tab, Toggle Sidebar, Toggle Source Control, Open Folder, Filter Projects, Reset Zoom, or Open Keyboard Shortcuts)
- **THEN** the Status Bar displays a compact temporary hint showing the action name and its effective keybinding for approximately 2.2 seconds without overlapping the terminal or replacing Toast notifications

#### Scenario: Clicking another worktree or project in the Explorer
- **WHEN** shortcut hints are enabled and the user clicks a different worktree within the current project (when the project has multiple worktrees) or clicks a different project (when multiple projects are visible)
- **THEN** the Status Bar displays a discreet hint with the corresponding worktree or project navigation shortcut pair

#### Scenario: No hint when triggered via keyboard or when disabled
- **WHEN** the user invokes an action using a keyboard shortcut, OR shortcut hints are turned off in the Keyboard Shortcuts modal, OR the action's shortcut has been cleared/disabled
- **THEN** no click shortcut hint is displayed in the Status Bar

#### Scenario: Rapid clicks replace the current hint without queuing
- **WHEN** the user clicks a second shortcut-backed control while a previous hint is still visible
- **THEN** the Status Bar replaces the hint immediately and resets the auto-dismiss timer

### Requirement: Persist custom keybindings and shortcut hint preference
The system SHALL persist user keybinding overrides and the shortcut hints toggle in `state.json` while remaining backwards compatible with existing state files.

#### Scenario: Persist only customized overrides and disabled bindings
- **WHEN** the user customizes or disables one or more shortcuts and restarts the application
- **THEN** `state.json` stores only the overridden action entries (using `null` for disabled bindings) and restores them on startup, while unmodified actions continue using platform defaults

#### Scenario: Persist shortcut hints toggle
- **WHEN** the user toggles off click-triggered shortcut hints and restarts the application
- **THEN** `shortcutHints: false` is restored from `state.json` and click hints remain disabled

#### Scenario: Legacy state files without shortcut fields
- **WHEN** `state.json` omits `keybindings` or `shortcutHints`
- **THEN** the application hydrates cleanly with platform defaults and shortcut hints enabled
