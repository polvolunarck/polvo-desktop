# ADR 0050 — Workspaces dinâmicos estilo GNOME e overview ligado por IPC

Data: 2026-12-20. Estado: aceita e implementada (prova por
testes automatizados com cliente Wayland in-process e socket
IPC real; VM e hardware real pendentes — ver "Não provado").

## Contexto

Depois do layout flutuante (ADR 0048) e dos protocolos
(ADR 0049), os workspaces do compositor próprio ainda eram o
modelo da Fase 10: a poda de vazios existia mas nunca era
chamada, Super+9 criava workspaces até o 9, não havia atalho
para mover janela entre workspaces, focar uma janela de outro
workspace não trocava de workspace, e o overview do shell só
existia contra o Niri — o `polvo-shell` lançado pelo autostart
da sessão do compositor próprio subia sem IPC nenhum (painel/
dock/overview sem janelas reais), porque o único IPC era o do
Niri e o shell embutido (mesmo processo) não desenha nada.

## Decisões

### 1. Workspaces dinâmicos estilo GNOME

Política em `workspace.rs::normalize_dynamic`, aplicada pelo
`Compositor` depois de abrir/fechar/mover janela e de trocar
de workspace:

- Sempre um workspace vazio no fim da lista de cada saída;
  abrir/mover janela para ele faz nascer o próximo vazio.
- Vazio sem nome no meio da lista é removido (índices
  compactam), exceto o ativo: fechar a última janela do
  workspace onde você está não te joga para outro — ele some
  quando você sai dele. Vazio com nome (pedido via IPC) é
  mantido.
- Índice que não existe não cria nada: Super+9 com dois
  workspaces não faz nada, e Ctrl+Alt+Right no vazio do fim
  não cria outro atrás dele. (Antes, estilo Niri, criava até
  o índice pedido.)
- Janela nova abre no workspace atual (já era assim; agora
  com o vazio do fim nascendo atrás).
- Trocar de workspace foca a janela mais recentemente usada
  dele que não esteja minimizada (MRU filtrada); workspace
  vazio desfoca — sem foco preso na janela anterior.
  Minimizada nunca é restaurada pela troca.
- `focus_window` troca para o workspace da janela e
  desminimiza (clique no cartão do overview/dock, ativação).

### 2. Mover janela entre workspaces, atalho configurável

Seção `[shortcuts]` ganha `move_window_prefix`
(padrão `"Super+Shift"` → Super+Shift+1..9),
`move_window_previous`/`move_window_next` (padrão
Ctrl+Alt+Shift+Left/Right) e `overview_tap` (padrão `true`).
Mover segue a janela (troca para o destino e foca, como no
GNOME); mover ao vazio do fim faz nascer o próximo vazio.
A ação do shell via IPC (`MoveWindowToWorkspace`) não segue,
e se a janela que saiu era a focada o foco vai para a mais
recente que ficou (antes ficava preso numa janela invisível).

### 3. IPC próprio no mesmo fio do Niri

O compositor escuta `$XDG_RUNTIME_DIR/polvo-compositor.sock`
(arquivo 0600 dentro do diretório 0700 do usuário) e fala o
mesmo protocolo JSON de linhas do IPC do Niri — mesmos tipos
do `polvo-ipc`, mais `Window::is_minimized` e o evento
`OverviewToggle`, que o Niri não tem. Servidor em módulo
próprio (`ipc_server.rs`), tudo não-bloqueante servido no
tick de 16 ms do loop: sem thread nova, sem custo no caminho
de render, cliente lento/morto descartado com teto de buffer
(nunca bloqueia o compositor). O estado completo vai ao
conectar, como no Niri; ações one-shot aplicam pelo mesmo
`Compositor::apply_action` do shell embutido. Os eventos do
modelo vão para os dois consumidores sem um drenar o outro
(fila do embutido + espelho `broadcast` drenado pelo
servidor a cada tick).

A sessão exporta `POLVO_COMPOSITOR_SOCKET` (ambiente do
processo e dos filhos do autostart); o `polvo-shell`, com a
variável presente, usa o cliente do compositor próprio em
vez do Niri — mesmo `IpcClient`, mesma lógica de shell. O
loop do shell inclui o fd do IPC no `poll()`, então evento
acorda o shell na hora (sem esperar o timeout de 1 s).

### 4. Overview: toque em Super, estado real, sem miniaturas

Toque em Super (pressionar e soltar sem outra tecla nem
clique no meio — máquina de estado pura `shortcuts::SuperTap`,
desligável com `overview_tap = false`) pede ao shell para
alternar o overview pelo evento `OverviewToggle`. O overview
mostra as janelas de todos os workspaces ordenadas por
workspace, com título, app, ícone, workspace e estado real
(minimizada/em foco) no cartão; clicar numa janela foca e
troca de workspace se preciso e fecha; clicar numa pílula
troca de workspace e o overview fica aberto com o estado
novo; Esc fecha (teclado exclusivo do overlay, como antes).

**Sem miniaturas, de propósito:** capturar o buffer de cada
janela no compositor (renderizar superfícies em textura,
escalar, entregar ao shell por IPC/shm) é custo de GPU/CPU e
superfície de bug altos para o hardware alvo (Ironlake,
GLES 2.0) nesta etapa, e o cartão com título/app/workspace
já identifica a janela sem fingir imagem. Miniatura é
candidata a etapa própria, com medição.

### 5. Animações: adiadas, com motivo

Abrir/fechar janela e trocar de workspace animados exigiriam
interpolar posição/escala no plano de render (hoje filtro de
visibilidade + dano parcial) e, na troca de workspace,
desenhar dois workspaces ao mesmo tempo — mudança invasiva
no caminho quente, com risco para os invariantes de foco/
dano provados nas ADRs 0033–0049 e custo por quadro no
Ironlake. Não coube "sem inchar e sem risco" nesta etapa:
fica para uma etapa própria, desligável pela config
`animations` que já existe (hoje lida só pelo
`polvo-settings`; o compositor passará a honrá-la quando
animar). Nada foi fingido: sem animação, a troca é imediata
como antes.

### 6. Dependências: nenhuma nova

Só crates internas e a stdlib (socket Unix). Pins intocados
(Smithay =0.7.0, Rust 1.85.1). Código novo fora do
`server.rs`: `ipc_server.rs` e a política em `workspace.rs`;
o servidor ganhou só campos de estado e wiring.

## Não provado

- **VM/hardware real:** toque em Super abrindo o overview na
  tela, clique nos cartões/pílulas com mouse real, troca de
  workspace visual e o shell externo com painel/dock/
  overview reais na sessão do compositor — sem QEMU/GPU
  neste host e com o botão do mouse da VM nunca provado
  chegando ao libinput (Fases 17–23). A prova desta etapa
  são os testes automatizados: modelo dinâmico, atalhos e
  toque no harness Wayland in-process, e o fluxo do overview
  (conectar, estado real com minimizada, focar trocando de
  workspace, trocar de workspace) por socket Unix real com
  o cliente IPC de verdade.
- Multi-monitor: a política é por saída, mas o layout
  continua de uma saída (primária); workspace focado em
  saída secundária não foi exercitado.
- Shell externo morto/sem IPC: o toque em Super só registra
  o pedido (o overview é do shell); sem shell, nada abre —
  comportamento honesto, sem tela falsa.
