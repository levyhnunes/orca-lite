# Orca Lite

Gerenciador leve de projetos, terminais por abas e Git Worktrees construído com **Rust + Tauri v2 + React + xterm.js**.

## Stack e Arquitetura

### Backend (Rust + Tauri v2)
- **Framework Desktop:** [Tauri v2](https://v2.tauri.app/) (usa a WebView nativa do sistema operacional — WKWebView no macOS e WebView2 no Windows — com consumo bem menor de RAM que Electron)
- **Emulação PTY nativa:** `portable-pty` com streaming de bytes em tempo real via `tauri::ipc::Channel` (sem corromper sequências UTF-8) e limpeza automática de processos filhos ao fechar abas ou encerrar o app
- **Git Worktrees:** integração nativa via CLI `git` (`git worktree list/add/remove`, listagem de branches e criação automática em `../<repo>.worktrees/<branch>`)
- **Persistência:** `serde` / `serde_json` salvando projetos e último workspace ativo em `state.json` no diretório de dados do app
- **Plugins Tauri:** `tauri-plugin-dialog` (seletor nativo de pastas) e `tauri-plugin-opener` (abertura de links externos)

### Frontend
- **UI:** React 19 + TypeScript + Vite 6 + Tailwind CSS v4 + `lucide-react`
- **Estado:** Zustand
- **Terminal:** `@xterm/xterm` + `@xterm/addon-fit` + `@xterm/addon-web-links` + `@xterm/addon-webgl` (com fallback automático caso o limite de contextos WebGL seja atingido)

---

## Funcionalidades

- **Projetos persistidos:** adicione e remova pastas de projeto pela sidebar.
- **Abas persistentes em background:** troque entre abas, projetos e worktrees sem matar shells, builds ou agentes CLI (Claude Code, Codex, etc.).
- **Git Worktrees integradas:** detecta repositórios Git, lista worktrees existentes, cria novas worktrees a partir de qualquer branch e remove com opções `--force` e apagar branch local.
- **Atalhos de teclado (macOS):**
  - `⌘O` — Adicionar projeto
  - `⌘T` — Nova aba de terminal no workspace atual
  - `⌘W` — Fechar aba atual
  - `⌘1..9` — Ir para a aba N
  - `⌘⇧[` / `⌘⇧]` — Alternar entre abas
  - `⌘K` — Limpar terminal
  - Clique duplo no título da aba — Renomear aba

---

## Pré-requisitos

- **Node.js** (v20+) e **pnpm**
- **Rust / Cargo** (`rustup` ou Homebrew)
- **Git** instalado no `PATH`
- **No macOS:** Xcode Command Line Tools (`xcode-select --install`)
- **No Windows:** [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) e [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (já incluso no Windows 11)

---

## Como rodar em desenvolvimento

```bash
cd orca-lite
pnpm install
pnpm tauri dev
```

Para validar build do frontend e testes/compilação do Rust separadamente:

```bash
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## Como gerar o instalador (`.dmg` e `.exe`)

O Tauri gera o instalador nativo para o sistema operacional onde o build é executado.

### macOS (`.dmg` e `.app`)

Execute no macOS:

```bash
pnpm tauri build
```

Ou para gerar apenas o `.dmg`:

```bash
pnpm tauri build --bundles dmg
```

Os arquivos gerados ficam em:
- `src-tauri/target/release/bundle/dmg/Orca Lite_0.1.0_aarch64.dmg` *(ou `x64` em Macs Intel)*
- `src-tauri/target/release/bundle/macos/Orca Lite.app`

*(Para gerar um binário universal Apple Silicon + Intel, instale os targets `aarch64-apple-darwin` e `x86_64-apple-darwin` via `rustup` e rode `pnpm tauri build --target universal-apple-darwin`.)*

### Windows (`.exe` NSIS e `.msi`)

Execute em uma máquina **Windows** (ou em um workflow de CI com runner `windows-latest`, como o `tauri-apps/tauri-action` no GitHub Actions):

```powershell
pnpm install
pnpm tauri build
```

Ou para gerar apenas o instalador `.exe` (NSIS):

```powershell
pnpm tauri build --bundles nsis
```

Os arquivos gerados ficam em:
- `src-tauri\target\release\bundle\nsis\Orca Lite_0.1.0_x64-setup.exe`
- `src-tauri\target\release\bundle\msi\Orca Lite_0.1.0_x64_en-US.msi`
