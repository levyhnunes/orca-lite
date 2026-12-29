# release-cd Specification

## Purpose

Automates continuous delivery from `main` by analyzing Conventional Commits, verifying and packaging macOS Apple Silicon and Windows x64 installers, synchronizing repository version manifests, and publishing GitHub Releases.

## Requirements

### Requirement: Conventional-commit release analysis
On every push to `main`, the release pipeline MUST inspect commits since the latest `v*` tag (or the pushed commit range when no `v*` tag exists) and compute the next numeric Semantic Version (`MAJOR.MINOR.PATCH`) using the highest-precedence Conventional Commit bump (`major` for breaking changes, `minor` for `feat`, `patch` for `fix`).

#### Scenario: Feature commit triggers minor version bump
- **GIVEN** the latest release tag is `v0.1.0`
- **WHEN** a commit with subject `feat: add release workflow` is pushed to `main`
- **THEN** the pipeline determines a release is required with target version `0.2.0`

#### Scenario: Fix commit triggers patch version bump
- **GIVEN** the latest release tag is `v0.1.0`
- **WHEN** a commit with subject `fix: resolve Windows path quoting` is pushed to `main`
- **THEN** the pipeline determines a release is required with target version `0.1.1`

#### Scenario: Breaking change triggers major version bump
- **GIVEN** the latest release tag is `v0.2.1`
- **WHEN** a commit with a `!:` header (e.g., `feat!: drop legacy state format`) or a `BREAKING CHANGE:` footer is pushed to `main`
- **THEN** the pipeline determines a release is required with target version `1.0.0`

#### Scenario: Multiple commits apply highest bump precedence
- **GIVEN** the latest release tag is `v0.1.0`
- **WHEN** a push to `main` includes `chore: update docs`, `fix: handle empty diff`, and `feat: add branch filter`
- **THEN** the pipeline selects the highest bump (`minor`) and computes target version `0.2.0`

#### Scenario: Non-releasable commits skip builds and publication
- **GIVEN** the latest release tag is `v0.1.0`
- **WHEN** only non-releasable commits (`chore:`, `docs:`, `ci:`, `refactor:`, `style:`, `test:`) are pushed to `main`
- **THEN** the pipeline marks no release required and skips both platform build jobs and publication

#### Scenario: Initial release with no prior tag starts from current manifest version
- **GIVEN** no `v*` tag exists in the repository and `Cargo.toml` is at version `0.1.0`
- **WHEN** a `feat:` commit is pushed to `main`
- **THEN** the pipeline computes the initial release version `0.2.0` from `0.1.0`

### Requirement: Queued concurrency on main
The release pipeline MUST serialize overlapping runs on `main` in a queue without canceling an in-progress release so consecutive pushes cannot collide during manifest commit or tag publication.

#### Scenario: Rapid consecutive pushes execute sequentially
- **WHEN** a second releasable push lands on `main` while an earlier release run is still building
- **THEN** the earlier release run completes without cancellation and the second run waits in queue before analyzing and releasing

### Requirement: Cross-platform verification and packaging
When a release is warranted, the pipeline MUST run the Rust unit tests on both macOS Apple Silicon and Windows x64 and package an unsigned macOS Apple Silicon `.dmg` installer and an unsigned Windows x64 `.msi` installer stamped with the computed version.

#### Scenario: Both platforms pass verification and produce versioned installers
- **WHEN** the analysis stage determines target version `0.2.0`
- **THEN** the macOS Apple Silicon job runs the Rust unit tests and produces an unsigned `aarch64` `.dmg` installer with version `0.2.0`
- **AND** the Windows x64 job runs the Rust unit tests and produces an unsigned `x64` `.msi` installer with version `0.2.0`

#### Scenario: Failure on either platform blocks release publication
- **WHEN** verification tests or installer packaging fails on either macOS or Windows
- **THEN** the release pipeline fails and does not proceed to commit, tag, or publish a GitHub Release

### Requirement: Atomic version synchronization and tag creation
Only after both macOS and Windows builds succeed, the pipeline MUST update the version to `X.Y.Z` in `Cargo.toml`, `Cargo.lock`, and `Casks/orca-lite.rb`, commit `chore(release): vX.Y.Z` to `main` without triggering a recursive pipeline run, and create tag `vX.Y.Z` on that release commit.

#### Scenario: Successful builds synchronize manifests and push release commit without looping
- **WHEN** both macOS `.dmg` and Windows `.msi` build jobs succeed for version `0.2.0`
- **THEN** the pipeline updates `Cargo.toml`, `Cargo.lock`, and `Casks/orca-lite.rb` to `0.2.0`
- **AND** pushes commit `chore(release): v0.2.0` and tag `v0.2.0` to `main` without triggering a new workflow run

#### Scenario: Failed build leaves main and tags untouched
- **WHEN** either platform build fails before publication
- **THEN** no version bump commit is pushed to `main` and no `vX.Y.Z` tag is created

### Requirement: Automated GitHub Release publication
After pushing the release commit and tag, the pipeline MUST publish a live (non-draft) GitHub Release for `vX.Y.Z` containing both installers, commit-derived release notes, and unsigned installation instructions including the macOS quarantine removal command.

#### Scenario: Published release includes installers and unsigned installation guidance
- **WHEN** tag `v0.2.0` is pushed after successful builds
- **THEN** a published GitHub Release titled `v0.2.0` is created with the macOS Apple Silicon `.dmg` and Windows x64 `.msi` attached
- **AND** the release notes list the included commits and explain how to bypass unsigned-app warnings on macOS (`xattr -cr "/Applications/Orca Lite.app"`) and Windows SmartScreen

### Requirement: Updates replace the installed app
Installers MUST keep the identity of earlier releases, so that a new version replaces the installed one and keeps its state: bundle identifier `dev.arcadesunlabs.orca-lite` and app name `Orca Lite.app` on macOS, and MSI `UpgradeCode` `5024C8C9-A2DA-5037-A96A-21F5C6D1F92E` on Windows.

#### Scenario: Windows update over an earlier release
- **GIVEN** Orca Lite `0.2.3` was installed from its `.msi`
- **WHEN** the user runs the `.msi` of a later version
- **THEN** the later version replaces it, and only one Orca Lite is installed
