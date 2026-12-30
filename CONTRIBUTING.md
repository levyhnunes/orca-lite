# Contributing to Orca Lite

Thanks for your interest in improving Orca Lite!

## Before you start

- **Bugs and small fixes:** open a pull request directly.
- **New features or larger changes:** open an issue first, so we can agree on the approach before you write the code.

The main goal of this project is **high runtime performance with low resource use** (RAM, CPU, and GPU). Changes that add background work or slow down the terminal are unlikely to be accepted, even when they add convenience.

## Set up

Install the [prerequisites](README.md#prerequisites), fork the repository, and then run:

```bash
git clone https://github.com/<your-username>/orca-lite.git
cd orca-lite
cargo run
```

[AGENTS.md](AGENTS.md) describes the code layout and the architecture rules to preserve. Read it before changing the terminal, PTY, or agent messaging code. It applies to people as well as coding agents.

## Before you open a pull request

Run these commands and make sure they pass without warnings:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Add or update tests when you change behavior. CI runs the linter and the unit tests on macOS and Windows for every pull request. The tests in `tests/` need a Mac with a screen, so CI skips them: if you change the window or the terminal and have a Mac, run them there.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat`, `fix`, `docs`, ...): the release notes group commits by type.

Do not change version numbers or `Casks/orca-lite.rb`; the release workflow updates them.

## Releases

Merging to `main` does not publish anything. A maintainer publishes a release by pushing a version tag on a commit of `main`:

```bash
git switch main && git pull
git tag v0.4.0
git push origin v0.4.0
```

The version comes from the tag, and it must be higher than the last release. The workflow tests and builds both installers, commits the new version to `main`, and publishes the GitHub Release.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
