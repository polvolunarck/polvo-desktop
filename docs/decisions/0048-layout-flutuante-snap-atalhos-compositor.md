# ADR 0048 — Layout flutuante estilo GNOME, snap e atalhos configuráveis no compositor

Data: 2026-12-20. Estado: aceita e implementada (prova por
testes automatizados com cliente Wayland in-process; VM e
hardware real pendentes — ver "Não provado").

## Contexto

O compositor próprio abria toda janela em tela cheia, sem
flutuante nem snap; mover/redimensionar só existia para
janelas X11 (grab do XWM); os únicos atalhos eram Super+Q e
Ctrl+Alt+Backspace, hard-coded em `input.rs`. O objetivo é
a experiência GNOME minimalista e leve: janela flutuante,
snap nas bordas, maximizar/minimizar e os atalhos usuais,
sem custo no caminho de renderização e sem crescer o
`server.rs` (~5.800 linhas).

## Decisões

### 1. Modelo: placement + minimizada + restaurar + MRU + empilhamento

`CompositorWindow` ganha `placement`
(`Floating`/`SnappedLeft`/`SnappedRight`/`Maximized`/
`Fullscreen`), `minimized`, `restore_geometry` (a geometria
flutuante guardada ao sair do flutuante) e o
`WindowManagerState` ganha a ordem de uso recente (MRU,
para o Alt+Tab e para o foco após fechar/minimizar) e a
ordem de empilhamento (focar traz para a frente). O campo
`floating` continua, em sincronia com o placement, para o
`polvo-ipc`/shell não mudar.

### 2. Geometria pura em `layout.rs`, aplicação em `window_ops.rs`

Toda a geometria é função pura sobre retângulos: área útil
(saída menos `panel_height` da config), geometria inicial
(~2/3 da área útil, teto 1200×800, centralizada, cascata
de 24 px), snap meia-tela (a metade direita fica com o px
ímpar), maximizar na área útil, tela cheia na saída
inteira, redimensionar respeitando mínimo/máximo do
cliente, posição presa para a barra de título nunca ficar
inalcançável e restaurar debaixo do cursor ao arrastar
maximizada. `window_ops.rs` aplica: modelo, posição da
superfície, dano nas áreas antiga/nova e `configure` xdg
(tamanho + bounds + estados Activated/Maximized/
Fullscreen/TiledLeft/TiledRight/Suspended) ou `configure`
X11 (com `_NET_WM_STATE` via `set_maximized`/
`set_fullscreen`). O `server.rs` só ganhou o wiring dos
handlers (+114 linhas líquidas; a lógica nova vive nos
módulos novos). Sem alocação nova por quadro: o plano de
render só ganhou um filtro de visibilidade e a chave de
empilhamento; atalho é varredura linear de ~20 entradas
apenas em tecla pressionada.

### 3. Mover/redimensionar Wayland com grab validado

`xdg_toplevel.move`/`resize` viram `PointerGrab`
(`grab.rs`, mesmo padrão do grab X11): o serial tem de ser
o do grab implícito do clique sobre aquela superfície,
senão o pedido é recusado e registrado. Arrastar
maximizada/encaixada pelo título restaura o tamanho
flutuante debaixo do cursor (proporção horizontal do ponto
agarrado); redimensionar maximizada/tela cheia é ignorado;
encaixada redimensiona e vira flutuante. Ao soltar um
mover com o ponteiro numa borda (≤2 px): esquerda/direita
= snap meia-tela, topo = maximizar (topo vence os cantos);
restaurar volta para onde o arrasto começou. O grab X11
ganhou o mesmo snap ao soltar. Sem decoração do servidor
(xdg-decoration fora de escopo): quem pede move/resize é a
decoração do cliente; janela sem decoração usa os atalhos.

### 4. Atalhos configuráveis via `polvo-config`, sem hardcode

Seção `[shortcuts]` no TOML (`ShortcutsConfig`): `exit`
(lista), `switch_window`, `switch_window_backward`,
`close_window`, `snap_left`, `snap_right`, `maximize`,
`restore_or_minimize`, `workspace_prefix` (prefixo para
Super+1..9) e `workspace_previous`/`workspace_next`.
Padrões GNOME: Alt+Tab / Alt+Shift+Tab, Alt+F4,
Super+Left/Right/Up/Down, Super+1..9, Ctrl+Alt+Left/Right,
e a saída mantida (Super+Q, Ctrl+Alt+Backspace). Formato
`"Mod+Tecla"`, casamento exato de modificadores, string
vazia desliga, inválido/duplicado é ignorado com aviso no
log (nunca derruba a sessão). A resolução é
`shortcuts.rs`; a sessão local carrega a config na
abertura (TOML inválido = aviso + padrões). O
`is_exit_shortcut` hard-coded foi removido.

Alt+Tab fotografa a ordem MRU do workspace focado no
primeiro Tab e anda na foto enquanto o Alt estiver
pressionado (sem reordenar no meio); soltar o Alt encerra.
Minimizada entra na lista e restaura ao ser escolhida.
Ctrl+Alt+Right no último workspace cria o seguinte
(workspaces dinâmicos).

### 5. Foco: clique traz para a frente; fechar/minimizar usa MRU

Sem regredir as ADRs 0033–0042: o seat de teclado continua
seguindo o modelo via `refresh_keyboard_focus` (com o seat
grudento X11 intacto) e o fallback do seat para janela sem
superfície viva continua sendo a próxima viva de menor id
(ADR 0041). O que muda é o modelo: fechar ou minimizar a
focada passa o foco à mais recentemente usada não
minimizada do workspace; clicar foca e traz para a frente
(empilhamento); janela minimizada ou de outro workspace
não desenha, não recebe clique nem foco de teclado.
Fechar (Alt+F4 ou ação do shell) pede o fecho ao cliente
(`xdg_toplevel.close`/fechar X11, via fila drenada no
tick) — a janela só sai do modelo quando o cliente a
destrói; antes, o fechar pelo shell removia o modelo e
deixava o cliente órfão.

### 6. Dependência nova: só interna

`polvo-compositor` passa a depender de `polvo-config`
(crate do próprio workspace, sem dependência externa nova
e sem ciclo: `polvo-config` só depende de `polvo-core`).
Pins intocados (Smithay =0.7.0, Rust 1.85.1).

## Fora de escopo (não feito, de propósito)

Animações, tela de bloqueio, dmabuf, novos protocolos
(xdg-decoration, fractional-scale, viewporter), tiling.
Multi-monitor continua sem layout (uma saída de layout; o
`fullscreen_request` com saída pedida usa a primária).
Minimizada não é exposta ao shell via `polvo-ipc` (o dock
mostra a janela como normal; clicar foca e restaura).

## Não provado

- **VM/hardware real:** arrastar/redimensionar com o mouse
  de verdade, snap visual, Alt+Tab na sessão real e o
  comportamento com clientes reais (foot/GTK/Chromium)
  não foram provados nesta etapa — o botão do mouse
  emulado da VM nunca foi provado chegando ao libinput
  (Fases 17–23) e não havia QEMU instalado neste host.
  A prova desta etapa são os testes automatizados com
  cliente Wayland in-process (move/resize/snap/maximize/
  fullscreen/minimize/atalhos/foco), nas duas toolchains.
- Cliente que ignora o `configure` de tamanho (buffer
  fora do placement) desenha no tamanho dele na posição
  do placement; a geometria do modelo não é desfeita por
  isso (só janela flutuante acompanha o tamanho do buffer).
