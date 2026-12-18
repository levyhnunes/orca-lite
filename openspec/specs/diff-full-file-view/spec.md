# diff-full-file-view Specification

## Purpose

Allows users to opt in to viewing a file's full unified diff—including all unchanged context lines alongside inline additions and deletions—for individual files in the Git panel's Changes and History views without regressing navigation speed or memory usage.

## Requirements

### Requirement: Toggle full-file unified diff mode per file
The system SHALL provide a toggle control in the diff viewer header that switches the currently selected file between compact hunks (3 lines of context) and full-file unified diff mode in both the Changes and History tabs.

#### Scenario: Enable full-file view for a modified working-tree file
- **WHEN** the user is viewing a modified file in the Changes tab and activates the full-file toggle
- **THEN** the diff viewer displays the complete unified diff of the file with unchanged lines alongside inline additions and deletions

#### Scenario: Enable full-file view for a file in commit history
- **WHEN** the user is viewing a modified file of a selected commit in the History tab and activates the full-file toggle
- **THEN** the diff viewer displays the complete unified diff of that file for the selected commit

#### Scenario: Return to compact hunks mode
- **WHEN** full-file mode is active for the current file and the user toggles it off
- **THEN** the diff viewer returns to displaying compact hunks with 3 lines of surrounding context

### Requirement: Automatic reset to compact mode on navigation
The system SHALL reset the diff viewer to compact hunks mode whenever the user selects a different file, selects a different commit, switches between the Changes and History tabs, or switches workspaces.

#### Scenario: Switching to another file resets mode
- **WHEN** full-file mode is active on one file and the user selects a different file in the list
- **THEN** the newly selected file loads in compact hunks mode and the toggle reflects the inactive state

#### Scenario: Switching commits or tabs resets mode
- **WHEN** full-file mode is active and the user selects a different commit or switches between Changes and History
- **THEN** the viewer resets to compact hunks mode for the next loaded diff

### Requirement: Contextual toggle visibility
The system SHALL hide the full-file toggle for binary files and for non-truncated added, untracked, or deleted files whose entire content is already shown, while keeping it visible whenever context lines are omitted, the diff is truncated, or full-file mode is currently active.

#### Scenario: Toggle hidden on binary files
- **WHEN** the selected file is binary
- **THEN** the full-file toggle is not displayed in the diff viewer header

#### Scenario: Toggle hidden on non-truncated added, untracked, or deleted files
- **WHEN** the selected file has status added, untracked, or deleted and its diff is not truncated
- **THEN** the full-file toggle is not displayed in the diff viewer header

#### Scenario: Toggle shown on truncated added, untracked, or deleted files
- **WHEN** an added, untracked, or deleted file hits the compact diff truncation cap
- **THEN** the full-file toggle is displayed so the user can view more lines up to the full-file cap

### Requirement: Scroll anchoring and flicker-free mode switching
The system SHALL keep the currently displayed diff visible with a subtle loading indicator while reloading the same file in the opposite mode, and SHALL anchor scroll position to the currently visible code line (or the first changed line when toggling from the top) instead of resetting to line 1.

#### Scenario: Toggling from compact to full-file preserves code position
- **WHEN** the user activates full-file mode while viewing a changed region midway through a file
- **THEN** the existing diff stays visible until the full-file diff arrives and the viewport scrolls to keep the viewed line (or the first changed line with a few lines of context above) in view

#### Scenario: Toggling from full-file back to compact preserves region
- **WHEN** the user deactivates full-file mode while viewing a region of the file
- **THEN** the viewport scrolls to the closest matching line or hunk in the compact diff rather than jumping blindly to an unrelated area

### Requirement: Clean presentation of full-file diffs
The system SHALL omit the leading single-hunk separator row when full-file mode renders the entire file from line 1 without omitted regions.

#### Scenario: Full file starts directly at line 1
- **WHEN** full-file mode is active and the diff contains a single hunk starting at line 1
- **THEN** the diff viewer renders line 1 at the top without a redundant hunk header separator row

### Requirement: Bounded streaming limits and truncation recovery
The system SHALL enforce bounded byte and line caps when streaming diffs, using a higher cap in full-file mode (2 MB / 25,000 lines) than in compact mode (256 KB / 4,000 lines), terminating diff generation early when the cap is exceeded, and offering a direct action to return to compact hunks when full-file mode is truncated.

#### Scenario: Medium-large file renders completely in full-file mode
- **WHEN** the user enables full-file mode on a file exceeding 4,000 lines but within 25,000 lines and 2 MB
- **THEN** the complete file diff is displayed without truncation

#### Scenario: Oversized file truncates safely with quick fallback
- **WHEN** a file exceeds the full-file byte or line limit
- **THEN** the system stops streaming early, displays a truncation banner explaining that only the first lines are shown, and provides a one-click control to switch back to compact hunks

### Requirement: Bounded memory for cached commit diffs
The system SHALL bound cached commit diffs by both entry count and total byte size, separating compact and full-file entries so full-file previews cannot grow memory unboundedly or return stale modes.

#### Scenario: Compact and full-file cache entries do not collide
- **WHEN** the user views a commit file in compact mode, toggles to full-file mode, and toggles back to compact mode
- **THEN** each mode retrieves the diff corresponding to that mode without cross-mode cache contamination

#### Scenario: Large full-file diffs stay within cache memory budget
- **WHEN** the user inspects multiple large files in full-file mode across commit history
- **THEN** the cache evicts older entries (or skips caching oversized entries) so retained diff memory remains strictly within the configured byte budget
