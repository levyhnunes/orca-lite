# Orca Lite

Lightweight desktop workspace, tabbed terminal, and Git Worktree manager built with **Rust + [GPUI](https://www.gpui.rs/) + `alacritty_terminal`**.

Designed for minimal RAM, CPU, and GPU use while running multiple shells and CLI coding agents in parallel.

---

## Features

- **Project & Workspace Management:** Add, filter, and remove project folders from a resizable, collapsible sidebar. Customize projects with per-project emojis, go back and forward between workspaces, and reveal a workspace in the file manager.
- **Persistent Background Terminal Tabs:** Switch between tabs, projects, and worktrees without killing running shells, dev servers, builds, or CLI agents. Double-click any tab title to rename it, or restart exited sessions in place. On macOS, shells and agents also keep running when you quit or update the app, and their tabs come back when you reopen it. Closing a tab ends its shell.
- **Integrated Git Worktrees:** Automatically detects Git repositories, lists existing worktrees, creates new worktrees from any branch (defaulting to `../<repo>.worktrees/<branch>`), and removes worktrees with optional `--force` and local branch deletion.
- **Git Changes, History & Review:** Inspect pending changes, browse commit history, and read diffs side by side or unified. The full-window review marks each file as reviewed, and drops the mark when the file changes again.
- **Review Comments for Agents:** Comment on diff lines as in a GitHub pull request, then paste every comment, with its lines, into the agent's tab. Nothing is submitted for you: Enter stays with you.
- **CLI Agent Status Badges (Hooks):** Built-in local hook server with one-click setup for **Claude Code**, **Codex CLI**, **Antigravity CLI**, and **Grok CLI**, showing live agent states (`working`, `waiting`, `done`) across tabs and workspaces.
- **Agent-to-Agent Messaging:** agents in tabs of the same project can talk to each other with `orca-lite-msg` (e.g. Claude runs `orca-lite-msg send --to grok "review src/pty.rs"`, Grok answers with `orca-lite-msg reply m_1 "..."`). Messages wait until the target agent finishes its turn, so nothing is typed over its work. If the agent is not open yet, Orca Lite opens it in a new background tab of the project and shows a notice. Installing an agent's hooks also gives it an `orca-lite` skill, so asking it to "send this to Grok via Orca Lite" is enough. Run `orca-lite-msg --help` in an Orca Lite terminal.
- **Terminal Ergonomics:**
  - Terminal font zoom (`⌘+` / `⌘-` / `⌘0`)
  - Drag-and-drop files onto the window to paste shell-escaped paths into the active terminal
  - Clickable URLs and OSC 8 hyperlinks opened in the system browser
  - Smooth wheel scrolling tuned for both normal scrollback and mouse-tracking TUIs (`vim`, `htop`, Claude Code, etc.)
- **Themes & Layouts:** Seven color themes (**Dark Modern**, **Light Modern**, **Graphite**, **Midnight**, **Obsidian**, **Nordic**, and **Paper**), an option to use a neutral terminal palette, and two window layouts, **Classic** and **Minimal**.

---

## Installation

Download the latest prebuilt installer from [GitHub Releases](https://github.com/levyhnunes/orca-lite/releases).

> **Note:** Prebuilt installers are currently **unsigned** (not notarized with an Apple Developer certificate or signed with a Windows Authenticode certificate).

### macOS (Apple Silicon)

**Option 1 — Homebrew (recommended):**

The Homebrew Cask automatically clears macOS Gatekeeper quarantine on install and upgrade:

```bash
brew tap levyhnunes/orca-lite https://github.com/levyhnunes/orca-lite
brew install --cask orca-lite
```

To upgrade later:

```bash
brew update && brew upgrade --cask orca-lite
```

**Option 2 — Manual `.dmg` download:**

1. Download the `.dmg` from the latest release, open it, and drag **Orca Lite** into **Applications**.
2. Because the app is unsigned, macOS Gatekeeper on Apple Silicon will typically report that **"Orca Lite.app" is damaged and can't be opened** for browser downloads. Clear the quarantine attribute once in Terminal before opening:

```bash
xattr -cr "/Applications/Orca Lite.app"
```

### Windows (x64 — `.msi`)

1. Download and run the `.msi` installer from the latest release.
2. If Windows Defender SmartScreen displays a warning, click **More info** and then **Run anyway**.

---

## Keyboard Shortcuts (macOS)

| Shortcut | Action |
| --- | --- |
| `⌘O` | Add project |
| `⌘P` | Open project filter menu |
| `⌘B` | Toggle sidebar |
| `⌘T` | New terminal tab in the active workspace |
| `⌘W` | Close active tab |
| `⌘1`–`⌘9` | Switch to tab N |
| `⌘⇧[` / `⌘⇧]` | Switch to previous / next tab |
| `⌘+` / `⌘-` / `⌘0` | Zoom terminal font in / out / reset |
| `⌘K` | Clear terminal |
| Double-click tab title | Rename tab |

---

## Tech Stack & Architecture

Native code, with no WebView or JavaScript:

- **UI:** [GPUI](https://www.gpui.rs/), drawn on the GPU (Metal on macOS, Direct3D 11 on Windows).
- **Terminal:** `portable-pty` and `alacritty_terminal`. Each tab's reader thread parses output straight into its grid, so background tabs do no work on the UI thread. Only visible rows are painted. On macOS a small separate process owns the shells, so they outlive the window.
- **Git Integration:** Non-blocking `git` CLI wrappers for worktree management (`list`/`add`/`remove`), branch listing, working tree status, commit history, and bounded diffs. `notify` watches repository metadata, so there is no polling.
- **Agent Hook Server:** Local loopback HTTP listener (`tokio`) receiving structured lifecycle events from CLI agent hooks and messages between agents.
- **Persistence:** `serde_json` state in `state.gpui.json` inside the app data directory. The first run imports the `state.json` of version 0.2 and earlier, and never writes to it.

[AGENTS.md](AGENTS.md) describes the code layout, and [bench/README.md](bench/README.md) how performance is measured.

---

## Prerequisites

- **Rust / Cargo** (`rustup` or Homebrew)
- **Git** available in `PATH`
- **macOS:** Xcode Command Line Tools (`xcode-select --install`)
- **Windows:** [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)

---

## Development

```bash
cargo run
```

Checks:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests in `tests/` drive a real window, so they only run on macOS; elsewhere they pass without doing anything.

---

## Building Installers

The installer is built for the operating system you run on, and lands in `target/bundle`.

### macOS (`.app` and `.dmg`)

```bash
packaging/macos.sh
```

### Windows (`.msi`)

```powershell
cargo install cargo-packager --version 0.11.8 --locked
cargo build --release
cargo packager --release
```

---

## Contributing

Pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks, and commit message rules.

## License

[MIT](LICENSE)
