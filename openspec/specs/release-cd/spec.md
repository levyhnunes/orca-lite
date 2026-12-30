# release-cd Specification

## Purpose

Automates continuous delivery from version tags on `main` by verifying and packaging macOS Apple Silicon and Windows x64 installers, synchronizing repository version manifests, and publishing GitHub Releases with notes built from Conventional Commits.

## Requirements

### Requirement: Releases start from a version tag
The release pipeline MUST run only when a tag in the form `vMAJOR.MINOR.PATCH` is pushed, and MUST use the tag's numeric version as the release version. It MUST fail before building when the tagged commit is not on `main`, or when the version is not higher than the highest `v*` tag already reachable from it.

#### Scenario: Version tag starts a release
- **GIVEN** the latest release tag is `v0.3.0`
- **WHEN** tag `v0.4.0` is pushed on a commit of `main`
- **THEN** the pipeline builds and publishes version `0.4.0`

#### Scenario: Pushing commits does not release
- **WHEN** commits of any type, including `feat` and `fix`, are pushed to `main` without a version tag
- **THEN** no release run starts

#### Scenario: Other tags do not release
- **WHEN** a tag such as `v0.4.0-beta.1` or `nightly` is pushed
- **THEN** no release run starts

#### Scenario: Tag outside main is refused
- **WHEN** a version tag is pushed on a commit that is not on `main`
- **THEN** the pipeline fails before building either installer

#### Scenario: Version that does not go up is refused
- **GIVEN** the latest release tag is `v0.3.0`
- **WHEN** tag `v0.2.9` is pushed on a later commit of `main`
- **THEN** the pipeline fails before building either installer

### Requirement: Queued release runs
The release pipeline MUST NOT run two releases at the same time, and MUST NOT cancel a release in progress.

#### Scenario: A second tag waits for the first
- **WHEN** a second version tag is pushed while an earlier release is still building
- **THEN** the earlier release completes and the second one starts after it

### Requirement: Cross-platform verification and packaging
For each release, the pipeline MUST run the Rust unit tests on both macOS Apple Silicon and Windows x64 and package an unsigned macOS Apple Silicon `.dmg` installer and an unsigned Windows x64 `.msi` installer stamped with the tag's version.

#### Scenario: Both platforms pass verification and produce versioned installers
- **WHEN** tag `v0.2.0` is accepted
- **THEN** the macOS Apple Silicon job runs the Rust unit tests and produces an unsigned `aarch64` `.dmg` installer with version `0.2.0`
- **AND** the Windows x64 job runs the Rust unit tests and produces an unsigned `x64` `.msi` installer with version `0.2.0`

#### Scenario: Failure on either platform blocks release publication
- **WHEN** verification tests or installer packaging fails on either macOS or Windows
- **THEN** the release pipeline fails and does not proceed to commit to `main` or publish a GitHub Release

### Requirement: Version synchronization after the builds
Only after both macOS and Windows builds succeed, the pipeline MUST update the version to `X.Y.Z` in `Cargo.toml`, `Cargo.lock`, and `Casks/orca-lite.rb` and commit `chore(release): vX.Y.Z` to `main`. The pushed tag MUST stay on the commit it was created on.

#### Scenario: Successful builds synchronize manifests
- **WHEN** both macOS `.dmg` and Windows `.msi` build jobs succeed for tag `v0.2.0`
- **THEN** the pipeline updates `Cargo.toml`, `Cargo.lock`, and `Casks/orca-lite.rb` to `0.2.0`
- **AND** pushes commit `chore(release): v0.2.0` to `main` without moving the tag or starting another release

#### Scenario: Failed build leaves main untouched
- **WHEN** either platform build fails before publication
- **THEN** no version commit is pushed to `main` and no GitHub Release is published

### Requirement: Automated GitHub Release publication
After pushing the release commit, the pipeline MUST publish a live (non-draft) GitHub Release for `vX.Y.Z` containing both installers, release notes listing the commits since the previous version tag, and unsigned installation instructions including the macOS quarantine removal command.

#### Scenario: Published release includes installers and unsigned installation guidance
- **WHEN** the builds for tag `v0.2.0` succeed and the release commit is pushed
- **THEN** a published GitHub Release titled `v0.2.0` is created with the macOS Apple Silicon `.dmg` and Windows x64 `.msi` attached
- **AND** the release notes list the included commits and explain how to bypass unsigned-app warnings on macOS (`xattr -cr "/Applications/Orca Lite.app"`) and Windows SmartScreen

### Requirement: Updates replace the installed app
Installers MUST keep the identity of earlier releases, so that a new version replaces the installed one and keeps its state: bundle identifier `dev.arcadesunlabs.orca-lite` and app name `Orca Lite.app` on macOS, and MSI `UpgradeCode` `5024C8C9-A2DA-5037-A96A-21F5C6D1F92E` on Windows.

#### Scenario: Windows update over an earlier release
- **GIVEN** Orca Lite `0.2.3` was installed from its `.msi`
- **WHEN** the user runs the `.msi` of a later version
- **THEN** the later version replaces it, and only one Orca Lite is installed
