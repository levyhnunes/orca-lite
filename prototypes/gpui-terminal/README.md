# Orca Lite em GPUI

O Orca Lite reescrito em GPUI 0.3.0 e `alacritty_terminal` 0.26, com as mesmas funções do app
Tauri. É um crate isolado; o app Tauri não depende dele.

```bash
cargo run --release                      # abre os projetos do Orca Lite
./bundle.sh                              # gera o .app e o .dmg em target/bundle (macOS)
./copy-tabs.py                           # abre com as mesmas abas do Orca Lite em uso
cargo test                               # unitários + testes na janela (macOS)
```

## Interface

Há dois layouts, com as mesmas funções. A escolha fica em "Color Theme" (Layout) e é salva:

- Classic (padrão): o visual do app, com barra de título, barra de atividades, explorador, abas
  e barra de status (`chrome.rs` e `sidebar.rs`).
- Minimal (`minimal.rs`): só a barra de título, com voltar, avançar e a pílula do workspace; o
  explorador em linhas arredondadas, com os botões no rodapé; as abas sobre o terminal, com
  "Review" e "Finder" à direita. O terminal fica num cartão, com uma barra embaixo: branch,
  ↑/↓ do upstream, a pasta (um clique copia) e +/− com os arquivos alterados (um clique abre a
  revisão). A barra lê o Git ao trocar de worktree, ao voltar para a janela, quando o agente
  termina uma vez e quando o repositório muda; nunca por timer. A revisão ocupa a janela abaixo
  da barra de título.

Só o layout em uso tem painéis montados. Nos dois há o que o app não tem:

- Voltar e avançar entre os workspaces abertos, nas setas da barra de título.
- Mostrar a pasta do workspace no Finder (no Classic, o botão de pasta na barra de abas).
- Revisão das mudanças (⇧⌘G, o botão da branch na barra de abas ou "Review"): toma o lugar do
  terminal, e Esc volta a ele. À esquerda ficam os arquivos alterados, cada um com um círculo de
  "revisado". À direita fica o diff, lado a lado (com espaço) ou unificado. R marca o arquivo e
  passa ao próximo. A marca cai sozinha quando o arquivo muda depois de revisado. O relógio troca
  para o histórico de commits. Arquivos só com linhas novas, ou só com removidas, ficam em uma
  coluna. Não há stage nem descarte: o app também não tem.
- Comentários para o agente, como numa revisão de PR do GitHub: passe o mouse numa linha do
  diff e aperte o "+"; arraste para pegar várias, ou Shift+clique num "+" para estender. A caixa
  abre logo abaixo das linhas. Enter ("Start a review"/"Add to review") guarda o comentário, que
  fica no diff como "Pending" e numa lista embaixo dos arquivos, mesmo se a revisão fechar.
  ⌘↩ ("Send") cola todos, com as linhas e o diff, na aba do worktree que teve um agente por
  último (ou na aba ativa) e volta ao terminal. Nada é enviado sozinho: o Enter fica com você.
  Um programa sem colagem segura (bracketed paste) não recebe nada, porque executaria linha
  por linha.

## O que vem do app Tauri

- `agent_hooks.rs`, `git.rs`, `git_watcher.rs`, `messaging.rs` e `store.rs` são os mesmos
  arquivos, compilados aqui sem cópia: o `build.rs` só troca o Tauri por `src/host.rs`, que
  também faz o papel do `PtyManager` para as mensagens entre agentes (`orca-lite-msg`). Um agente
  aberto por mensagem começa numa aba em segundo plano, como no app.
- Os temas vêm do `index.css` e do `themes.ts`; os emojis, do `emoji.ts`. Um teste confere os
  ids e as teclas padrão dos atalhos contra o `shortcuts.ts`.
- A primeira execução parte do `state.json` do app, que nunca é gravado. Daí em diante o
  protótipo usa o próprio `state.gpui.json`, na mesma pasta.
- Os hooks dos agentes são os mesmos: instalar ou remover em um app vale para o outro.

## Desempenho (18/12/2026, Apple M5, 16 GB, tela de 60 Hz)

5 abas com 10 mil linhas de scrollback, um projeto e o painel Git fechado. Mediana de 3 rodadas
de cada app, alternadas. Memória é `phys_footprint` do app mais os processos do WebKit.

| | Tauri | GPUI | Diferença |
|---|---|---|---|
| Memória, 5 abas | 560 MB | 225 MB | -60% |
| Memória ao final do roteiro | 1033 MB | 253 MB | -75% |
| Pico de memória | 1243 MB | 293 MB | -76% |
| Scroll a 60 Hz (ciclos de CPU) | 1,13 G/s | 0,24 G/s | -79% |
| TUI repintando a 60 fps (ciclos) | 1,09 G/s | 0,64 G/s | -41% |
| `cat` de 106 MB (ciclos, total) | 6,4 G | 2,7 G | -58% |

Ressalvas:

- As grades não são iguais: 128x34 no GPUI e 130x39 no Tauri, que desenha ~17% mais células.
- O TUI varia entre rodadas (0,47 a 0,66 no GPUI; 1,00 a 1,18 no Tauri), e em uma de cada app
  a janela desenhou só 45 a 47 quadros por segundo.
- O app Tauri foi instrumentado (`bench/tauri.patch`), o que soma um pouco de CPU; por isso o
  consumo ocioso não entra na tabela.

## Diferenças em relação ao app

- Remover um worktree só fecha as abas depois que o Git aceita; no app elas fecham antes.
- Clicar em uma notificação abre a aba que a gerou.
- Com as notificações bloqueadas no macOS, não há aviso: o GPUI não informa a permissão.
- O ponto de "esperando resposta" não pulsa, e o indicador de "trabalhando" gira a 8 passos por
  segundo: animar a 60 Hz redesenharia a janela enquanto o agente trabalha.
- Linhas do diff com mais de 2000 caracteres são cortadas.

## O que os testes cobrem

`tests/visual.rs` usa shell e vim reais, renderizados com Metal fora da tela, com entrada
simulada, em três processos paralelos:

- terminal: acentos, CJK, emoji, tecla morta, seleção, links, scrollback, mouse no vim, OSC 777,
  Cmd+K, fim e reinício do shell;
- worktrees: navegar, criar, remover, diff (inclusive arquivo inteiro) e histórico;
- diálogos: temas, atalhos (gravar, conflito), renomear aba, instalar hooks e receber um evento
  pelo script deles, filtro de projetos, emoji e o estado salvo em disco.

`tests/window.rs` abre uma janela de verdade: duplo clique na barra de título, menus e Cmd+M.
As imagens ficam em `target/visual`. `ORCA_VISUAL_CLAUDE=<binário>` inclui a tela inicial do
Claude Code.

## Não validado

- Teclado e IME físicos, trackpad real e uma sessão longa do Claude Code.
- A notificação aparecer na tela: só o conteúdo e as regras de envio têm teste.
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
