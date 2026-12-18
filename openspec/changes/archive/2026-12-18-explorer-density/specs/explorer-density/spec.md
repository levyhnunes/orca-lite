# explorer-density Specification

## Purpose

Provides selectable compact and comfortable spacing modes for the Explorer sidebar so users can choose between maximum vertical density and wider, more scannable project and worktree rows without affecting terminal viewport height.

## ADDED Requirements

### Requirement: Explorer sidebar density modes
The system SHALL support two Explorer sidebar layout densities, `compact` (default) and `comfortable`, applied exclusively to the Explorer project and worktree list.

#### Scenario: Default compact mode preserves existing layout
- **WHEN** the user launches the application with no saved density preference
- **THEN** the Explorer renders in `compact` mode using `24px` project and worktree rows, `22px` "New worktree..." rows, and no vertical gap between project blocks

#### Scenario: Comfortable mode increases row height and group spacing
- **WHEN** the user selects `comfortable` density
- **THEN** the Explorer renders project rows at `30px`, worktree rows at `28px`, "New worktree..." rows at `26px`, slightly increased internal gaps and text size, and vertical spacing between project blocks while leaving the Title Bar, Tab Bar, Activity Bar, Status Bar, and Terminal viewport dimensions unchanged

### Requirement: Quick toggle in Explorer header
The system SHALL provide a single-click toggle button in the Explorer header to switch between `compact` and `comfortable` modes.

#### Scenario: Toggle from compact to comfortable
- **WHEN** the Explorer is in `compact` mode and the user clicks the density toggle button in the Explorer header
- **THEN** the Explorer switches immediately to `comfortable` mode and the button's visual state and tooltip reflect the active mode

#### Scenario: Toggle from comfortable back to compact
- **WHEN** the Explorer is in `comfortable` mode and the user clicks the density toggle button in the Explorer header
- **THEN** the Explorer switches immediately back to `compact` mode

### Requirement: Appearance modal density selector
The system SHALL expose a `Compact` / `Comfortable` density selector inside the Appearance (`Color Theme`) modal synchronized with the Explorer header toggle.

#### Scenario: Change density from the Appearance modal
- **WHEN** the user opens the Appearance modal and selects `Comfortable` or `Compact`
- **THEN** the Explorer updates immediately to the chosen density and the Explorer header toggle reflects the same active mode

### Requirement: Persist sidebar density preference
The system SHALL persist the user's selected Explorer density in `state.json` and restore it on subsequent launches, maintaining backwards compatibility with existing `state.json` files.

#### Scenario: Restore saved comfortable density across restarts
- **WHEN** the user switches to `comfortable` density, closes the application, and reopens it
- **THEN** the Explorer hydrates directly in `comfortable` mode

#### Scenario: Legacy state without sidebarDensity field
- **WHEN** `state.json` does not contain a `sidebarDensity` field or contains an unrecognized value
- **THEN** the application loads without error and falls back to `compact` mode
