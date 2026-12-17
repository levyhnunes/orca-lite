# git-panel-shortcut Specification

## Purpose

Provides a global keyboard shortcut to toggle the Git (Source Control) panel for the active Git workspace and surfaces discreet shortcut hints across the interface so users can discover and use it without leaving the keyboard.

## Requirements

### Requirement: Toggle Git panel via global keyboard shortcut
The system SHALL toggle the Git (Source Control) panel open and closed when the user presses `⌘⇧G` while an active workspace is a Git repository, refreshing repository Git status when opening.

#### Scenario: Open Git panel from active terminal in a Git workspace
- **WHEN** the active workspace is a Git repository, the Git panel is closed, no modal is open, and the user presses `⌘⇧G` (including while focus is inside the terminal)
- **THEN** the Git panel opens, repository Git status is refreshed, and the key event is not forwarded to the terminal

#### Scenario: Close Git panel when already open
- **WHEN** the active workspace is a Git repository, the Git panel is open, no modal is open, and the user presses `⌘⇧G`
- **THEN** the Git panel closes and focus returns to the terminal view

#### Scenario: Ignore shortcut when active workspace is not a Git repository
- **WHEN** no workspace is active or the active workspace is not a Git repository, and the user presses `⌘⇧G`
- **THEN** the Git panel remains closed and no Git refresh is triggered

#### Scenario: Ignore shortcut when a modal or non-terminal form control is focused
- **WHEN** a modal dialog is open or focus is in a text input, textarea, or select control outside the terminal, and the user presses `⌘⇧G`
- **THEN** the shortcut is ignored and the Git panel state does not change

### Requirement: Discreet visible shortcut hint in the Tab Bar
The system SHALL display a discreet `⌘⇧G` hint inside the Git branch toggle button on the right side of the Tab Bar when the active workspace is a Git repository with a branch name.

#### Scenario: Hint visible on standard window widths
- **WHEN** the active workspace is a Git repository with a branch name and the window width meets the standard (`sm`) breakpoint
- **THEN** the Tab Bar branch button renders the branch name alongside a muted monospace `⌘⇧G` hint without truncating the hint

#### Scenario: Hint hidden on very narrow viewports
- **WHEN** the window width is narrower than the `sm` breakpoint
- **THEN** the inline `⌘⇧G` hint inside the Tab Bar branch button is hidden so the branch name retains space

#### Scenario: Hint legibility when Git panel is active
- **WHEN** the Git panel is open and the Tab Bar branch button is in its active visual state
- **THEN** the inline `⌘⇧G` hint remains legible against the active button background

### Requirement: Shortcut discoverability in tooltips and empty state
The system SHALL include `⌘⇧G` in the tooltips of all Git panel toggle and close controls and in the Empty State keyboard shortcuts reference.

#### Scenario: Hover tooltips on workbench Git controls
- **WHEN** the user inspects the tooltip (`title`) of the Git toggle button in the Tab Bar, Activity Bar, Title Bar, or Status Bar (for a Git repository), or the close button in the Git panel header
- **THEN** the tooltip text includes `(⌘⇧G)`

#### Scenario: Empty State keyboard shortcuts list
- **WHEN** no workspace is active and the Empty State view is displayed
- **THEN** the Keyboard Shortcuts list includes an entry for toggling Source Control with keys `⌘`, `⇧`, and `G`
