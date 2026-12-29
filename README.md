# Orca Lite

Lightweight desktop workspace, tabbed terminal, and Git Worktree manager built with **Rust + Tauri v2 + React + xterm.js**.

Designed for minimal RAM, CPU, GPU VRAM, DOM, and IPC overhead while running multiple shells and CLI coding agents in parallel.

---

## Features

- **Project & Workspace Management:** Add, filter, and remove project folders from a resizable, collapsible sidebar. Customize projects with per-project emojis (including the native macOS Character Palette picker).
- **Persistent Background Terminal Tabs:** Switch between tabs, projects, and worktrees without killing running shells, dev servers, builds, or CLI agents. Double-click any tab title to rename it, or restart exited sessions in place.
- **Integrated Git Worktrees:** Automatically detects Git repositories, lists existing worktrees, creates new worktrees from any branch (defaulting to `../<repo>.worktrees/<branch>`), and removes worktrees with optional `--force` and local branch deletion.
- **Git Changes & History Panel:** Docked or expanded side panel to inspect working tree pending changes, browse commit history, and view unified file diffs.
- **CLI Agent Status Badges (Hooks):** Built-in local hook server with one-click setup for **Claude Code**, **Codex CLI**, **Antigravity CLI**, and **Grok CLI**, showing live agent states (`working`, `waiting`, `done`) across tabs and workspaces.
- **Agent-to-Agent Messaging:** agents in tabs of the same project can talk to each other with `orca-lite-msg` (e.g. Claude runs `orca-lite-msg send --to grok "review src/pty.rs"`, Grok answers with `orca-lite-msg reply m_1 "..."`). Messages wait until the target agent finishes its turn, so nothing is typed over its work. If the agent is not open yet, Orca Lite opens it in a new background tab of the project and shows a notice. Installing an agent's hooks also gives it an `orca-lite` skill, so asking it to "send this to Grok via Orca Lite" is enough. Run `orca-lite-msg --help` in an Orca Lite terminal.
- **Terminal Ergonomics:**
  - Terminal font zoom (`⌘+` / `⌘-` / `⌘0`)
  - Drag-and-drop files onto the window to paste shell-escaped paths into the active terminal
  - Clickable URLs and OSC 8 hyperlinks opened in the system browser
  - Smooth wheel scrolling tuned for both normal scrollback and mouse-tracking TUIs (`vim`, `htop`, Claude Code, etc.)
- **Themes:** Four built-in color themes (**Midnight**, **Obsidian**, **Nordic**, and **Paper**) plus an option to use the native default terminal palette.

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

### Linux (Debian/Ubuntu x64 — `.deb`)

Requires Ubuntu 24.04+ or a distribution with glibc 2.39+. Download the `.deb` from the latest release and install it from the download folder:

```bash
sudo apt install ./Orca.Lite_*_amd64.deb
```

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

### Backend (Rust + Tauri v2)
- **Desktop Framework:** [Tauri v2](https://v2.tauri.app/) using the OS native WebView (WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux) for a much smaller memory footprint than Electron.
- **Native PTY Emulation:** `portable-pty` with raw binary streaming over `tauri::ipc::Channel` (zero Base64 overhead), adaptive output coalescing (0ms latency when idle, bounded burst batching), per-session locking, and automatic child process cleanup on tab close or app exit.
- **Git Integration:** Non-blocking `git` CLI wrappers for worktree management (`list`/`add`/`remove`), branch listing, working tree status, commit history, and bounded diffs.
- **Agent Hook Server:** Local loopback HTTP listener (`tokio`) receiving structured lifecycle events from CLI agent hooks and forwarding them to the UI.
- **Persistence & Plugins:** `serde` / `serde_json` storing workspace and UI state in `state.json` inside the app data directory, plus `tauri-plugin-dialog` (native folder picker) and `tauri-plugin-opener` (external URL opening).

### Frontend
- **UI:** React 19, TypeScript (strict), Vite 6, Tailwind CSS v4, and `lucide-react`.
- **State:** Zustand v5 with serialized reactive persistence.
- **Terminal:** `@xterm/xterm` (`@xterm/addon-fit`, `@xterm/addon-web-links`, `@xterm/addon-webgl`) managed imperatively outside React so at most one terminal viewport is mounted and at most one WebGL context is active at any time (with automatic fallback if WebGL context is unavailable or lost).

---

## Prerequisites

- **Node.js** (v20+) and **pnpm**
- **Rust / Cargo** (`rustup` or Homebrew)
- **Git** available in `PATH`
- **macOS:** Xcode Command Line Tools (`xcode-select --install`)
- **Windows:** [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) and [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (pre-installed on Windows 11)
- **Linux (Debian/Ubuntu):** `sudo apt install build-essential curl pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev`

---

## Development

```bash
pnpm install
pnpm tauri dev
```

To validate the frontend build and Rust tests/compilation separately:

```bash
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
```

---

## Building Installers (`.dmg`, `.exe`, and `.deb`)

Tauri builds native installers for the operating system on which the build is executed.

### macOS (`.dmg` and `.app`)

Run on macOS:

```bash
pnpm tauri build
```

Or build only the `.dmg`:

```bash
pnpm tauri build --bundles dmg
```

Generated artifacts:
- `src-tauri/target/release/bundle/dmg/Orca Lite_0.1.0_aarch64.dmg` *(or `x64` on Intel Macs)*
- `src-tauri/target/release/bundle/macos/Orca Lite.app`

*(To build a universal Apple Silicon + Intel binary, install the `aarch64-apple-darwin` and `x86_64-apple-darwin` targets via `rustup` and run `pnpm tauri build --target universal-apple-darwin`.)*

### Windows (`.exe` NSIS and `.msi`)

Run on **Windows** (or in a CI workflow using a `windows-latest` runner, such as `tauri-apps/tauri-action` on GitHub Actions):

```powershell
pnpm install
pnpm tauri build
```

Or build only the `.exe` (NSIS) installer:

```powershell
pnpm tauri build --bundles nsis
```

Generated artifacts:
- `src-tauri\target\release\bundle\nsis\Orca Lite_0.1.0_x64-setup.exe`
- `src-tauri\target\release\bundle\msi\Orca Lite_0.1.0_x64_en-US.msi`

### Linux (`.deb`)

Run on Linux:

```bash
pnpm tauri build --bundles deb
```

Generated artifact:
- `src-tauri/target/release/bundle/deb/Orca Lite_0.1.0_amd64.deb`

---

## Contributing

Pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks, and commit message rules.

## License

[MIT](LICENSE)
