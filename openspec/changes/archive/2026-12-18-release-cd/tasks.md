# Tasks

## 1. Release Versioning & Notes Script

- [x] 1.1 Create `.github/scripts/release-version.mjs` with `analyze` (parses Conventional Commits since the latest `v*` tag or push range, computes next numeric `MAJOR.MINOR.PATCH` version, skips non-releasable commits, and generates Markdown release notes with unsigned macOS `xattr -cr` and Windows SmartScreen installation instructions) and `apply <version>` (updates `package.json`, `src-tauri/tauri.conf.json`, and `[package] version` in `src-tauri/Cargo.toml`) subcommands; verify both subcommands run cleanly via CLI dry-run.
- [x] 1.2 Add unit tests in `.github/scripts/release-version.test.mjs` covering `feat`, `fix`, `!:` / `BREAKING CHANGE` precedence, non-releasable commit skipping, initial no-tag baseline from `package.json`, release notes formatting, and manifest patching without mutating dependency versions; verify all tests pass with `node --test .github/scripts/release-version.test.mjs`.

## 2. GitHub Actions CD Workflow

- [x] 2.1 Create `.github/workflows/release.yml` triggered on `push` to `main` with `permissions: { contents: write }` and `concurrency: { group: release-main, cancel-in-progress: false }`, implementing the `analyze` job (`ubuntu-latest`, `fetch-depth: 0`) that outputs `should_release`, `version`, and release notes; verify workflow YAML parses cleanly and matches `release-version.mjs` outputs.
- [x] 2.2 Add the parallel `build-macos` (`macos-latest`, `aarch64-apple-darwin`, `--bundles dmg`) and `build-windows` (`windows-latest`, `x86_64-pc-windows-msvc`, `--bundles msi`) jobs gated on `needs.analyze.outputs.should_release == 'true'`, configuring pnpm v12 + Node + Rust toolchain + `Swatinem/rust-cache`, running `pnpm build` and `cargo test --manifest-path src-tauri/Cargo.toml`, applying the computed version locally, building each unsigned installer, and uploading the `.dmg` and `.msi` artifacts; verify job conditions, targets, bundle flags, and artifact paths match `src-tauri/tauri.conf.json`.
- [x] 2.3 Add the atomic `publish` job (`ubuntu-latest`, `needs: [analyze, build-macos, build-windows]`) that synchronizes `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `src-tauri/Cargo.lock` (`cargo update --workspace --offline` / `-p orca-lite`), commits `chore(release): vX.Y.Z` and pushes to `main` via `GITHUB_TOKEN`, creates tag `vX.Y.Z`, downloads both platform artifacts, and publishes a non-draft GitHub Release (`gh release create`) with the `.dmg`, `.msi`, and generated release notes; verify the job runs only when both builds succeed and handles `origin/main` fast-forward/rebase safely.

## 3. End-to-End Verification

- [x] 3.1 Verify `.github/scripts/release-version.test.mjs` passes with `node --test .github/scripts/release-version.test.mjs` and validate `.github/workflows/release.yml` syntax (no YAML errors or undefined outputs/expressions).
- [x] 3.2 Run repository verification: `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm all pass with 0 errors and 0 warnings.
