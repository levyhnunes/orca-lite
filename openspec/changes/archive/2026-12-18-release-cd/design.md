# Design

## Context

Orca Lite is a Tauri v2 desktop application hosted on GitHub (`levyhnunes/orca-lite`) with no existing `.github/workflows/` setup or git tags. The app version (`0.1.0`) is tracked in three manifests (`package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`) plus `src-tauri/Cargo.lock`. Recent `main` history already follows Conventional Commits (`feat:`, `chore:`), the frontend uses `pnpm` v12 (`pnpm-workspace.yaml` with `allowBuilds`), and platform-specific Rust code is already gated with `#[cfg(target_os = "macos")]` / `#[cfg(windows)]`.

See `proposal.md` for motivation and scope boundaries.

## Goals / Non-Goals

**Goals:**
- Deliver an atomic, zero-loop CD workflow on `push` to `main` that produces verified macOS Apple Silicon (`.dmg`) and Windows x64 (`.msi`) installers on GitHub Releases.
- Keep CI fast and economical by skipping macOS/Windows runners when no releasable commits exist and caching pnpm + Rust build artifacts.
- Keep version calculation and manifest synchronization self-contained, deterministic, and unit-testable without adding heavy third-party release frameworks.
- Keep the workflow cleanly extensible for future Apple Developer / Windows code signing by leaving signing env vars optional.

**Non-Goals:**
- Signing or notarizing installers in this change.
- Managing multi-branch release channels (`beta`/`nightly`) or Release PRs.
- Adding runtime auto-update logic to the Tauri binary.

## Runtime & Invariants Impact

- **RAM, CPU, GPU VRAM, DOM nodes, IPC overhead**: Zero impact. All changes live in `.github/` CI workflows and helper scripts; no frontend runtime code, Rust application code, or Tauri plugins are added or modified.
- **AGENTS.md invariants**: Fully preserved. Terminal lifecycle, single WebGL context, binary PTY channel streaming, non-blocking Rust commands, and single sources of truth are untouched.

## Decisions

### 1. Three-stage atomic pipeline (`analyze` -> parallel `build` -> `publish`)
```
push to main (concurrency: release-main, cancel-in-progress: false)
     |
     v
[1. analyze (ubuntu-latest)]
  - Read commits since latest v* tag (or push range if none)
  - Emit should_release, version, notes
     |
     +--> [2a. build-macos (macos-latest)]      +--> [2b. build-windows (windows-latest)]
     |      - pnpm build & cargo test           |      - pnpm build & cargo test
     |      - patch manifests locally           |      - patch manifests locally
     |      - tauri build --target              |      - tauri build --bundles msi
     |        aarch64-apple-darwin --bundles dmg|      - upload .msi artifact
     |      - upload .dmg artifact              |
     +-------------------+----------------------+
                         | (both succeed)
                         v
[3. publish (ubuntu-latest)]
  - Fetch/fast-forward main, patch manifests + Cargo.lock
  - Commit "chore(release): vX.Y.Z" & push via GITHUB_TOKEN
  - Tag vX.Y.Z & gh release create with .dmg + .msi + notes
```

- **Rationale**: Validating and building *before* committing the version bump guarantees that a broken Windows or macOS build never pollutes `main` with an orphaned `chore(release)` commit or leaves a half-populated GitHub Release. Separating `publish` into a single `ubuntu-latest` job also eliminates multi-runner races when creating or editing the GitHub Release.
- **Alternatives considered**:
  - *Bump-commit in `analyze` before building*: rejected because a downstream build failure leaves a dangling version bump on `main`.
  - *Using `tauri-apps/tauri-action` directly in both matrix runners*: rejected because parallel runners editing the same GitHub Release introduce draft/publish coordination complexity and do not natively enforce our atomic commit-after-both-builds guarantee.

### 2. Zero-dependency Node.js release script (`.github/scripts/release-version.mjs`)
- **Rationale**: A small ESM script (run via Node on all three runners — `ubuntu-latest`, `macos-latest`, `windows-latest`) handles two focused subcommands:
  - `analyze`: parses Conventional Commit headers/footers (`feat`, `fix`, `!:`, `BREAKING CHANGE:`), computes the next numeric `MAJOR.MINOR.PATCH` version, and generates Markdown release notes grouped by type.
  - `apply <version>`: updates `package.json`, `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml` (only the `[package]` `version` line, never touching dependency versions), leaving `Cargo.lock` sync to `cargo update --workspace --offline` (or `cargo generate-lockfile` / `cargo metadata` update) in the publish job.
  Using plain Node avoids adding `semantic-release` + plugin chains to `package.json`, works identically on Windows/macOS/Linux without `sed`/`jq` portability bugs, and can be verified locally with Node's built-in test runner (`node --test`).
- **Alternatives considered**:
  - *`semantic-release`*: heavy npm dependency tree and needs custom exec plugins for `tauri.conf.json`, `Cargo.toml`, and `Cargo.lock`.
  - *`release-please`*: uses a Release PR model rather than releasing automatically on every releasable push to `main`.
  - *Inline shell (`awk`/`sed`/`jq`)*: fragile across macOS BSD `sed`, GNU `sed`, and Windows PowerShell.

### 3. Loop prevention and concurrency control
- **Rationale**: Pushing `chore(release): vX.Y.Z` with the default `GITHUB_TOKEN` (`permissions: { contents: write }`) does not trigger subsequent `on: push` workflow runs in GitHub Actions, preventing infinite release loops by platform design. As a belt-and-suspenders guard, `analyze` also treats `chore(release):` commits as non-releasable.
- Setting `concurrency: { group: release-main, cancel-in-progress: false }` queues overlapping pushes to `main` instead of canceling in-flight builds or causing non-fast-forward push races during `publish`.

### 4. Platform-specific build commands, toolchain pinning, and caching
- **macOS (`macos-latest`, Apple Silicon)**:
  - Runs `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, patches local manifests to `X.Y.Z`, and runs `pnpm tauri build --target aarch64-apple-darwin --bundles dmg`.
- **Windows (`windows-latest`, x64)**:
  - Runs `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, patches local manifests to `X.Y.Z`, and runs `pnpm tauri build --bundles msi`.
- **Tooling & cache**:
  - `pnpm/action-setup` pinned to pnpm v12 (matching `pnpm-workspace.yaml` `allowBuilds` syntax and local pnpm 12.x), `actions/setup-node` with pnpm store cache, `dtolnay/rust-toolchain` (`stable`, plus `aarch64-apple-darwin` target on macOS), and `Swatinem/rust-cache` (`workspaces: src-tauri -> target`).
- **Signing readiness**: Unsigned by default. Adding Apple signing/notarization later only requires passing `APPLE_CERTIFICATE*` / `APPLE_SIGNING_IDENTITY` / `APPLE_API_*` secrets to the macOS build step without altering job topology.

### 5. First-release commit range & Cargo.lock synchronization
- **First release (no `v*` tag yet)**: `analyze` reads the base version from `package.json` (`0.1.0`) and inspects commits in the push range (`github.event.before..HEAD`, or `HEAD` if `before` is all zeros). Once tag `v0.x.y` exists, subsequent runs always inspect `<latest_v_tag>..HEAD`.
- **`Cargo.lock` sync**: In `publish`, after updating `src-tauri/Cargo.toml`, run `cargo update --manifest-path src-tauri/Cargo.toml --workspace --offline` (or fallback to `cargo update -p orca-lite --manifest-path src-tauri/Cargo.toml`) so only the `orca-lite` package entry in `Cargo.lock` changes—never accidentally upgrading third-party crates during a release!

## Risks / Trade-offs

- **[Risk] Another commit lands on `main` while macOS/Windows builds are running** → **Mitigation**: `concurrency` queues the next workflow run; in `publish`, fetch `origin/main` and rebase the `chore(release): vX.Y.Z` commit onto `origin/main` (or retry push once) only if `origin/main` moved, while tagging the exact released commit or the rebased release commit. If a non-trivial conflict occurs, fail cleanly without creating a tag or release so the queued run supersedes it cleanly.
- **[Risk] Repository branch protection on `main` blocks `GITHUB_TOKEN` pushes** → **Mitigation**: Works out of the box when `main` allows workflow `contents: write`. If strict PR-only branch protection is enabled later, document switching `publish` to a GitHub App token or repository ruleset bypass.
- **[Risk] Unsigned macOS `.dmg` triggers Gatekeeper "app is damaged" warning on Apple Silicon / Sequoia** → **Mitigation**: Every GitHub Release body includes a concise "Installation (Unsigned Builds)" section with the exact `xattr -cr "/Applications/Orca Lite.app"` command for macOS and the SmartScreen "More info -> Run anyway" step for Windows.
- **[Risk] WiX `.msi` rejects non-numeric prerelease versions** → **Mitigation**: `analyze` strictly emits numeric `MAJOR.MINOR.PATCH` SemVer strings validated before builds start.
- **[Risk] Windows build failures not previously exercised in CI** → **Mitigation**: Both `pnpm build` and `cargo test` run inside the `windows-latest` job before bundling; any Windows-specific compile or test issue blocks publication cleanly and surfaces immediately on the first run.

## Migration Plan

1. Add `.github/scripts/release-version.mjs` with unit tests covering Conventional Commit parsing, bump precedence, initial no-tag baseline, and manifest patching.
2. Add `.github/workflows/release.yml` with `permissions: { contents: write }` and `concurrency` queueing.
3. Verify locally (`node --test`, `pnpm build`, `cargo test`, `cargo build`) and push to `main` with a `feat:` commit to trigger the inaugural `v0.2.0` release (or push as `chore:`/`ci:` first if testing the skip-release path before the first `feat:` release).
4. **Rollback**: Deleting or disabling `.github/workflows/release.yml` completely reverts the CD pipeline with zero impact on the application.
