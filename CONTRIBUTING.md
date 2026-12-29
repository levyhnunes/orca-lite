# Contributing to Orca Lite

Thanks for your interest in improving Orca Lite!

## Before you start

- **Bugs and small fixes:** open a pull request directly.
- **New features or larger changes:** open an issue first, so we can agree on the approach before you write the code.

The main goal of this project is **high runtime performance with low resource use** (RAM, CPU, GPU, DOM nodes, and IPC). Changes that add background work or slow down the terminal are unlikely to be accepted, even when they add convenience.

## Set up

Install the [prerequisites](README.md#prerequisites), fork the repository, and then run:

```bash
git clone https://github.com/<your-username>/orca-lite.git
cd orca-lite
pnpm install
pnpm tauri dev
```

[AGENTS.md](AGENTS.md) describes the code layout and the architecture rules to preserve. Read it before changing the terminal, PTY, or agent messaging code. It applies to people as well as coding agents.

## Before you open a pull request

Run these commands and make sure they pass without warnings:

```bash
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --manifest-path src-tauri/Cargo.toml
```

Add or update Rust unit tests when you change backend behavior. CI runs the frontend build and the tests on macOS, Windows, and Linux for every pull request.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/). Merging to `main` can publish a release automatically, and the commit messages decide the version:

| Commit | Release |
| --- | --- |
| `fix: ...` | Patch |
| `feat: ...` | Minor |
| `feat!: ...`, or a `BREAKING CHANGE:` footer | Major |
| `docs:`, `chore:`, `ci:`, `refactor:`, `test:`, ... | None |

Do not change version numbers or `Casks/orca-lite.rb`; the release workflow updates them.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
