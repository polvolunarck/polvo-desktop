# 0023 — Sessão do compositor próprio no LightDM e XWayland (Fase 12)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 12 deixou o compositor próprio funcional como sessão
local (`--local-session`) e com geometria X11 de verdade. Falta
preparar o que ele precisa para aparecer como sessão no login
(LightDM) — sem torná-lo padrão e sem remover Niri/Polvo
Desktop/GNOME — e fechar o item XWayland da Fase 11 (o pacote
no Trixie e a geometria no modelo).

## Decisões

### 1. Sessão no LightDM (preparação, não ativação)

- `packaging/session/polvo-compositor.desktop`:
  `Name=Polvo Desktop (compositor próprio)`,
  `Exec=/usr/bin/polvo-compositor-session`,
  `DesktopNames=PolvoCompositor`,
  `X-LightDM-DesktopName=PolvoCompositor` — nome distinto da
  sessão Niri (`Polvo`), para o LightDM mostrar as duas.
- `packaging/session/polvo-compositor-session`: falha limpo
  (exit 1 com mensagem) se `/usr/bin/polvo-compositor` não
  existir; senão `exec /usr/bin/polvo-compositor --local-session`.
- O pacote instala os dois arquivos
  (`usr/bin/polvo-compositor-session`,
  `usr/share/wayland-sessions/polvo-compositor.desktop`) via
  `build-deb.sh` e `debian/install` (mesma lista, os dois lados).
- O padrão NÃO muda: `polvo.desktop` continua existindo e o
  autologin continua apontando para ele; a sessão nova só
  aparece no seletor. A ativação no alvo é decisão futura
  (depois de provar quadros reais no alvo).

### 2. Dependências do binário `polvo-compositor`

`readelf -d target/release/polvo-compositor` (2026-12-09):
DT_NEEDED diretos — `libpipewire-0.3.so.0`, `libxkbcommon.so.0`,
`libgbm.so.1`, `libseat.so.1`, `libudev.so.1`, `libinput.so.10`,
`libwayland-server.so.0`, `libgcc_s.so.1`, `libc.so.6`.
Entraram no `Depends` do `debian/control`: `libgbm1`,
`libseat1`, `libudev1`, `libinput10`, `libwayland-server0`
(os demais já estavam lá pelo shell). `libdrm2` NÃO entra
direto: é dependência transitiva do `libgbm1`.

### 3. XWayland: pacote e geometria

- Pacote `xwayland` **2:24.1.6-1 no Debian 13 trixie**
  (amd64, 883 kB, 2.472 kB instalado, `/usr/bin/Xwayland`) —
  conferido em packages.debian.org/trixie/xwayland em
  2026-12-09. Entrou como `Recommends` (não `Depends`):
  sem ele o spawn falha limpo e a sessão segue sem X11.
- Geometria de verdade no modelo: `CompositorWindow` ganhou
  `geometry: (x, y, w, h)` (px lógicos) com
  `WindowManagerState::set_geometry`; `SurfaceState` ganhou
  posição `(x, y)`; `open_window` usa o modo atual da saída
  do workspace como geometria inicial (tela cheia).
- `X11MoveResizeGrab` (`x11_grab.rs`): grab do ponteiro no
  padrão do anvil — no motion, calcula a geometria nova
  (`move_geometry`/`resize_geometry`, tamanho mínimo 1 px,
  ao encolher pela esquerda/topo a posição acompanha para
  o lado oposto ficar fixo), chama `surface.configure(...)`
  e atualiza o modelo (`set_window_geometry_for_x11`);
  no botão que iniciou o grab, desfaz o grab. O movimento
  do ponteiro fica capturado durante o grab (não vai para o
  cliente) e os size hints do X11 não são honrados (limite
  documentado).
- `XwmHandler::configure_request` grava a geometria no
  modelo antes de conceder; `configure_notify` atualiza;
  `resize_request`/`move_request` iniciam o grab (antes eram
  no-op).

## Consequências

- O `.deb` passa a conter `polvo-compositor`,
  `polvo-compositor-session` e `polvo-compositor.desktop`
  (verificado com `dpkg-deb -c` — ver STATUS.md).
- O `Depends` cresceu em 5 pacotes (todos com esses nomes
  no trixie, conferido em 2026-12-09: `libgbm1`,
  `libinput10` 1.26.2-1, `libseat1` 0.9.1-1, `libudev1`
  257.1-6 e `libwayland-server0` 1.23.0-1 — listas de
  pacotes do live-build trixie e dependências do
  `libweston-14-0`/`kodi-bin` no trixie).

## O que falta (só no alvo)

- Nenhuma janela X11 real foi mapeada (sem binário Xwayland
  neste host): o spawn, o `X11Wm`, o grab de mover/
  redimensionar e a geometria só serão provados no alvo.
- A sessão no LightDM nunca foi aberta: o seletor mostrar
  "Polvo Desktop (compositor próprio)" e a sessão subir
  (com quadro real) só serão provados no alvo.
- Clipboard X11 ↔ Wayland: o `wl_data_device` da Fase 12
  (ADR 0022) é Wayland ↔ Wayland; a ponte com a seleção
  X11 (o `X11Wm` do Smithay tem o mecanismo) fica para a
  próxima fase.
