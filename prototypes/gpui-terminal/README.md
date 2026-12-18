# Spike: Orca Lite em GPUI

Protótipo go/no-go em GPUI 0.3.0 e `alacritty_terminal` 0.26: projetos, worktrees, abas,
terminal, status dos agentes e painel Git. É um crate isolado; o app Tauri não depende dele.
O `git.rs` do app é compilado aqui sem alteração (ver `build.rs`) e os temas vêm do
`index.css` e do `themes.ts` dele. O `state.json` é só lido, nunca gravado.

```bash
cargo run --release                      # abre os projetos do Orca Lite
./copy-tabs.py                           # idem, com as mesmas abas do Orca Lite em uso
cargo test                               # unitários + teste visual fora da tela (macOS)
```

Atalhos iguais aos do app: Cmd+T/W/1-9, Cmd+Shift+[ ], Cmd+Alt+↑↓ (worktree),
Cmd+Shift+↑↓ (projeto), Cmd+Shift+G (Git), Cmd+B, Cmd+O, Cmd +/-/0.

## Resultado com a interface (18/12/2026, Apple M5, 16 GB, tela de 60 Hz)

5 abas com 10 mil linhas de scrollback. Memória é `phys_footprint` do app mais os processos do
WebKit. GPUI: mediana de 3 rodadas (2 no TUI, a terceira foi coberta). Tauri: 1 rodada de
controle, próxima das medianas da manhã (548 MB, 1009 MB, 1,06, 1,16 e 6,42).

| | Tauri | GPUI | Diferença |
|---|---|---|---|
| Memória, 5 abas | 556 MB | 261 MB | -53% |
| Memória ao final do roteiro | 1046 MB | 287 MB | -73% |
| Scroll a 60 Hz (ciclos de CPU) | 1,25 G/s | 0,25 G/s | -80% |
| TUI repintando a 60 fps (ciclos) | 1,23 G/s | 0,53 e 0,78 G/s | -37% a -57% |
| `cat` de 106 MB (ciclos, total) | 6,5 G | 2,7 G | -59% |

Ressalvas:

- As grades não são iguais: 129x34 no GPUI e 130x39 no Tauri, que desenha ~15% mais células.
- O Tauri ainda faz mais: watcher de Git, servidor de hooks, notificações.
- O app Tauri foi instrumentado (`bench/tauri.patch`), o que soma um pouco de CPU; por isso o
  consumo ocioso não entra na tabela.
- A medição usa um projeto só e o painel Git fechado.

## Ainda não portado

Hooks dos agentes (o status vem só dos sinais do terminal), notificações, watcher de Git
(atualiza ao focar a janela), gravação de preferências e projetos, renomear aba, filtro de
projetos, escolha de emoji, atalhos configuráveis, fetch/pull e busca de branch no diálogo.
No diff, linhas longas rolam na horizontal em vez de quebrar.

## O que o teste visual cobre

Shell e vim reais, renderizados com Metal fora da tela, com entrada simulada: acentos, CJK,
emoji, composição de tecla morta, seleção, detecção de links, scrollback, mouse no vim,
OSC 777 e múltiplas abas. Na interface: navegar, criar e remover worktree, diff e histórico, em um
repositório descartável. `ORCA_VISUAL_CLAUDE=<binário>` inclui a tela inicial do Claude Code.

## Não validado

- Teclado e IME físicos, trackpad real e uma sessão longa do Claude Code.
- Windows e Linux; acessibilidade.
- Atualização sincronizada (modo 2026) que o programa nunca fecha: sem timeout, a tela fica
  parada até chegar mais saída.
- Uma aba só inicia o shell quando é desenhada pela primeira vez.

## Repetir a medição

Aplique `bench/tauri.patch` em uma **cópia** do repo, rode `pnpm tauri build --no-bundle` nela e:

```bash
bench/compare.sh "$PWD/target/release/orca-lite-gpui-proto" <cópia>/src-tauri/target/release/orca-lite /tmp/bench
```

Cada rodada leva ~1 min, usa um HOME descartável e é descartada se a janela for coberta
(o macOS para de desenhar janelas ocultas).
