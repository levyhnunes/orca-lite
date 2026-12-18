# explorer-navigation Specification

## Purpose

Provides keyboard shortcuts to cycle through worktrees within the active project and through visible projects in the Explorer sidebar without leaving the keyboard, preserving per-project workspace context and keeping the active item visible in the sidebar.

## ADDED Requirements

### Requirement: Navigate between worktrees of the active project
The system SHALL cycle forward and backward through the worktrees (`root` followed by linked worktrees in Explorer order) of the active project when the user presses the previous/next worktree shortcut.

#### Scenario: Cycle worktrees with wrap-around
- **WHEN** the active workspace belongs to a Git project with two or more worktrees and the user presses the next worktree shortcut (`⌘⌥↓` on macOS, `Ctrl+Alt+↓` on Windows/Linux) or previous worktree shortcut (`⌘⌥↑` on macOS, `Ctrl+Alt+↑` on Windows/Linux)
- **THEN** the system activates the next or previous worktree in Explorer order, wrapping from the last worktree to `root` and from `root` to the last worktree

#### Scenario: Auto-expand collapsed project when switching worktrees
- **WHEN** the active project is collapsed in the Explorer and the user triggers previous/next worktree navigation
- **THEN** the project expands in the Explorer so the newly selected worktree row is visible

#### Scenario: No-op for non-Git or single-worktree projects
- **WHEN** no workspace is active, or the active project is not a Git repository, or it has only one worktree
- **THEN** the worktree navigation shortcut performs no workspace change

### Requirement: Navigate between visible projects in the Explorer
The system SHALL cycle forward and backward through the currently visible projects in the Explorer (respecting any active project filter) when the user presses the previous/next project shortcut.

#### Scenario: Cycle visible projects with wrap-around
- **WHEN** two or more projects are visible in the Explorer and the user presses the next project shortcut (`⌘⇧↓` on macOS, `Ctrl+Shift+↓` on Windows/Linux) or previous project shortcut (`⌘⇧↑` on macOS, `Ctrl+Shift+↑` on Windows/Linux)
- **THEN** the system switches to the next or previous visible project in Explorer order, wrapping around at the ends and skipping projects hidden by an active project filter

#### Scenario: Remember last active worktree per project during the session
- **WHEN** the user previously worked in a linked worktree of Project B, switched to Project A, and navigates back to Project B via the project navigation shortcut
- **THEN** Project B activates its last-used worktree from the current session (falling back to Project B's `root` workspace if that worktree was removed or no worktree was visited yet)

#### Scenario: No-op when fewer than two visible projects exist
- **WHEN** zero or one project is visible in the Explorer and the user triggers previous/next project navigation
- **THEN** the active workspace does not change

### Requirement: Git panel compatibility and sidebar visibility during navigation
The system SHALL keep Source Control panel state coherent with the destination workspace and scroll the active Explorer item into view when navigating by keyboard.

#### Scenario: Preserve Git panel across Git workspaces and close on non-Git destination
- **WHEN** the Git (Source Control) panel is open and the user navigates to another workspace via worktree or project shortcuts
- **THEN** the Git panel remains open if the destination workspace is a Git repository, and closes automatically if the destination workspace is not a Git repository

#### Scenario: Auto-scroll active item into view in Explorer
- **WHEN** keyboard navigation activates a project or worktree row that is outside the Explorer's current scroll viewport (while the sidebar is visible)
- **THEN** the Explorer scrolls minimally (`block: "nearest"`) to bring the active row into view
