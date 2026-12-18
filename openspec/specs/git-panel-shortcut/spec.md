# git-panel-shortcut Specification

## Purpose

Provides a global keyboard shortcut to toggle the Git (Source Control) panel for the active Git workspace and surfaces discreet shortcut hints across the interface so users can discover and use it without leaving the keyboard.

## Requirements

### Requirement: Toggle Git panel via global keyboard shortcut
The system SHALL toggle the Git (Source Control) panel open and closed when the user presses the effective `toggleGitPanel` shortcut (default `⌘⇧G` on macOS and `Ctrl+Shift+G` on Windows/Linux, or the user's configured override) while an active workspace is a Git repository, refreshing repository Git status when opening.

#### Scenario: Open Git panel from active terminal in a Git workspace
- **WHEN** the active workspace is a Git repository, the Git panel is closed, no modal is open, and the user presses the effective `toggleGitPanel` shortcut (including while focus is inside the terminal)
- **THEN** the Git panel opens, repository Git status is refreshed, and the key event is not forwarded to the terminal

#### Scenario: Close Git panel when already open
- **WHEN** the active workspace is a Git repository, the Git panel is open, no modal is open, and the user presses the effective `toggleGitPanel` shortcut
- **THEN** the Git panel closes and focus returns to the terminal view

#### Scenario: Ignore shortcut when active workspace is not a Git repository
- **WHEN** no workspace is active or the active workspace is not a Git repository, and the user presses the effective `toggleGitPanel` shortcut
- **THEN** the Git panel remains closed and no Git refresh is triggered

#### Scenario: Ignore shortcut when binding is disabled
- **WHEN** the user has cleared/disabled the `toggleGitPanel` binding
- **THEN** pressing the former default shortcut does not toggle the Git panel or trigger a Git refresh

#### Scenario: Ignore shortcut when a modal or non-terminal form control is focused
- **WHEN** a modal dialog is open or focus is in a text input, textarea, or select control outside the terminal, and the user presses the effective `toggleGitPanel` shortcut
- **THEN** the shortcut is ignored and the Git panel state does not change

### Requirement: Discreet visible shortcut hint in the Tab Bar
The system SHALL display a discreet inline hint showing the effective `toggleGitPanel` shortcut inside the Git branch toggle button on the right side of the Tab Bar when the active workspace is a Git repository with a branch name and the binding is enabled.

#### Scenario: Hint visible on standard window widths
- **WHEN** the active workspace is a Git repository with a branch name, `toggleGitPanel` has an active binding, and the window width meets the standard (`sm`) breakpoint
- **THEN** the Tab Bar branch button renders the branch name alongside a muted monospace hint matching the platform and any user override (such as `⌘⇧G` on macOS or `Ctrl+Shift+G` on Windows/Linux) without truncating the hint

#### Scenario: Hint omitted when binding is disabled
- **WHEN** the user has cleared/disabled the `toggleGitPanel` shortcut
- **THEN** the Tab Bar branch button renders without an inline shortcut hint

#### Scenario: Hint hidden on very narrow viewports
- **WHEN** the window width is narrower than the `sm` breakpoint
- **THEN** the inline shortcut hint inside the Tab Bar branch button is hidden so the branch name retains space

#### Scenario: Hint legibility when Git panel is active
- **WHEN** the Git panel is open and the Tab Bar branch button is in its active visual state
- **THEN** the inline shortcut hint remains legible against the active button background

### Requirement: Shortcut discoverability in tooltips and empty state
The system SHALL include the effective `toggleGitPanel` shortcut in the tooltips of all Git panel toggle and close controls and in the Empty State keyboard shortcuts reference whenever the binding is enabled.

#### Scenario: Hover tooltips on workbench Git controls
- **WHEN** `toggleGitPanel` has an active binding and the user inspects the tooltip (`title`) of the Git toggle button in the Tab Bar, Activity Bar, Title Bar, or Status Bar (for a Git repository), or the close button in the Git panel header
- **THEN** the tooltip text includes the effective formatted shortcut (for example `(⌘⇧G)` on macOS or `(Ctrl+Shift+G)` on Windows/Linux)

#### Scenario: Empty State keyboard shortcuts list
- **WHEN** no workspace is active and the Empty State view is displayed
- **THEN** the Keyboard Shortcuts list reflects the effective `toggleGitPanel` key tokens for the active platform and user overrides (or omits the key pills when disabled)
