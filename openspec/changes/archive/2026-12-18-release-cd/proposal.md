# Proposal

## Why

Orca Lite currently has no automated release pipeline: building distributable installers for macOS and Windows requires manual local builds on each OS, manual version bumps across three manifest files, and manual GitHub Release uploads. Adding a continuous delivery (CD) workflow on `main` guarantees that every releasable change automatically produces verified, downloadable macOS and Windows installers on GitHub Releases.

## What Changes

- Add a GitHub Actions CD workflow triggered on `push` to `main` (with queued concurrency so rapid pushes never collide) that analyzes Conventional Commits since the last `v*` tag to determine whether a release is warranted and compute the next Semantic Version (`MAJOR.MINOR.PATCH`).
- Skip platform builds entirely when no releasable commits (`feat`, `fix`, or breaking changes) are present since the last tag, avoiding unnecessary macOS/Windows runner time on `chore:`/`docs:`/`ci:` commits.
- Run verification gates (`pnpm build` and `cargo test`) and package unsigned desktop installers in parallel across macOS Apple Silicon (`aarch64-apple-darwin` `.dmg`) and Windows x64 (`x86_64-pc-windows-msvc` `.msi`) before modifying repository history or creating a release.
- Atomically synchronize the computed version across `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `src-tauri/Cargo.lock`, commit `chore(release): vX.Y.Z` to `main` using `GITHUB_TOKEN` (preventing CI loops), create tag `vX.Y.Z`, and publish a GitHub Release with both installers attached, commit-derived release notes, and unsigned installation guidance (including macOS `xattr -cr` instructions).

### Out of Scope

- Code signing and notarization for macOS (Apple Developer ID / notarytool) and Windows (Authenticode).
- macOS Intel (`x86_64-apple-darwin`) or Universal (`universal-apple-darwin`) builds.
- Windows NSIS (`.exe`) or ARM64 installers, and Linux bundles (`.deb`, `.rpm`, `.AppImage`).
- In-app auto-updater integration (`tauri-plugin-updater` and `latest.json` manifest generation).
- Pull request CI workflows unrelated to releasing from `main`.

## Capabilities

### New Capabilities

- `release-cd`: Automated Conventional-Commit-driven versioning, cross-platform verification and packaging (macOS Apple Silicon `.dmg` and Windows x64 `.msi`), atomic release commit synchronization on `main`, and GitHub Release publication.

### Modified Capabilities

<!-- None. Existing runtime capabilities are unaffected. -->

## Impact

- **CI/CD**: Adds `.github/workflows/release.yml` (and any lightweight version-analysis/sync helper script used by the workflow).
- **Repository manifests (at release time)**: Automated `chore(release): vX.Y.Z` commits on `main` update `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `src-tauri/Cargo.lock`, plus create `vX.Y.Z` tags and GitHub Releases.
- **Runtime / App behavior**: Zero runtime changes to frontend or Rust application code.
