# reactive-worktrees Specification

## Purpose

Keeps project worktree lists, checked-out branch/HEAD indicators, and active workspace state automatically synchronized with external Git repository changes without requiring manual refresh or polling the working tree.

## Requirements

### Requirement: Automatic synchronization of external worktree changes
The system SHALL automatically update a project's worktree list across the workspace interface whenever worktrees are added, removed, moved, or pruned externally in Git.

#### Scenario: Worktree added outside the UI
- **WHEN** a user or tool runs `git worktree add` for an open Git project
- **THEN** the new worktree automatically appears under that project in the Sidebar without manual refresh

#### Scenario: Worktree moved outside the UI
- **WHEN** a user or tool runs `git worktree move` for an existing worktree of an open Git project
- **THEN** the worktree list automatically replaces the old worktree path with the new worktree path

#### Scenario: Worktree pruned outside the UI
- **WHEN** a user or tool runs `git worktree prune` removing stale worktree entries
- **THEN** the pruned worktrees are automatically removed from the project's Sidebar list

### Requirement: Automatic synchronization of branch and HEAD changes
The system SHALL automatically update the displayed branch name or detached HEAD indicator for the root repository and every linked worktree across the Sidebar, TitleBar, TabBar, and StatusBar when Git HEAD changes externally.

#### Scenario: Switching branches in the root worktree
- **WHEN** a user or tool switches branches in the root repository (e.g., `git switch` or `git checkout`)
- **THEN** the updated branch name is reflected automatically in the Sidebar and in the TitleBar, TabBar, and StatusBar when that workspace is active

#### Scenario: Switching branches in a linked worktree
- **WHEN** a user or tool switches branches or renames the checked-out branch inside a linked worktree
- **THEN** the updated branch name is reflected automatically for that worktree in the Sidebar and active workspace chrome

#### Scenario: Entering detached HEAD state
- **WHEN** a user or tool checks out a commit directly (detached HEAD) in the root repository or a linked worktree
- **THEN** the displayed label updates automatically to reflect the detached HEAD state and short commit hash

### Requirement: Cleanup and fallback on external worktree removal
When a linked worktree disappears from Git externally, the system SHALL terminate all terminal sessions associated with that worktree, remove its workspace tab state, and switch the active workspace to the project root if the removed worktree was active.

#### Scenario: Active worktree removed externally
- **WHEN** the currently active linked worktree is removed via `git worktree remove` or `git worktree prune` outside the UI
- **THEN** its terminal sessions are terminated, its workspace tab state is removed, the active workspace falls back to the project root, and a discreet toast notifies the user that the worktree was removed

#### Scenario: Inactive worktree with background tabs removed externally
- **WHEN** an inactive linked worktree that has open terminal tabs is removed externally
- **THEN** its terminal sessions are terminated, its workspace tab state is removed, the currently active workspace remains unchanged, and a discreet toast notifies the user

#### Scenario: UI-initiated worktree removal does not duplicate notifications
- **WHEN** the user removes a worktree through the application's Remove Worktree modal
- **THEN** the external-removal watcher handler does not display a duplicate removal toast or trigger duplicate cleanup

### Requirement: Detection of newly initialized Git repositories
The system SHALL detect when an open non-Git project folder becomes a Git repository and automatically upgrade it to a watched Git workspace upon window focus without watching the folder's working tree.

#### Scenario: Running git init in an open non-Git project
- **WHEN** a user initializes Git (`git init`) inside a project folder that was previously not a Git repository and returns focus to the application window
- **THEN** the project automatically updates to show Git repository state (root branch and worktree controls) and begins tracking subsequent Git metadata changes

### Requirement: Bounded overhead and no redundant updates
The system SHALL observe only Git repository metadata rather than project working trees, coalesce bursts of Git metadata writes, and suppress UI updates when observed repository metadata has not changed.

#### Scenario: Normal coding and build activity in the working tree
- **WHEN** files are edited, compiled, or installed inside a project's working tree (such as source files, `node_modules`, or build directories) without changing Git HEAD or worktrees
- **THEN** no Git metadata refresh is triggered and no unnecessary UI re-renders occur

#### Scenario: Unchanged repository metadata after Git write
- **WHEN** Git rewrites metadata files without changing the project's resulting branch or worktree list
- **THEN** no redundant state update is sent to the window

#### Scenario: Shared repository metadata across open projects
- **WHEN** a project is removed from the application or the application exits
- **THEN** all associated Git metadata watchers are stopped cleanly without leaking background tasks or OS handles
