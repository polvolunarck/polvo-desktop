# 0018 — Arquitetura do compositor próprio (Fase 10)

- Data: 2026-12-09
- Estado: aceita (preparação; o compositor NÃO substitui o Niri
  nesta fase)
- Contexto: ADR 0003 (híbrido: Niri primeiro, Smithay depois).
  A Fase 10 cria a base do compositor próprio sem quebrar a
  1ª geração: o shell sobre Niri continua sendo o caminho
  funcional e padrão.

## Decisão

Novo crate `polvo-compositor` (lib + binário
`polvo-compositor`), membro do workspace, com duas camadas
bem separadas:

### 1. Modelo de estado puro (testável sem GPU — o grosso da fase)

Módulos sem nenhuma dependência do Smithay e sem E/S, com
testes de máquina de estado:

- `output`: `OutputState` (nome, make/model, modos
  `OutputMode { width, height, refresh_millihz }`, modo
  corrente, escala fracionária em 1/120 — mesma unidade do
  `wp_fractional_scale_v1` da Fase 7 —, `Transform`,
  posição, primária) e `OutputSet` (adiciona/remove por
  nome, primária = menor nome, mesma regra determinística
  da Fase 7; `pick_mode` prefere o modo pedido, senão o
  maior com o refresh mais alto). É o modelo que o backend
  DRM alimenta com os modos reais do conector.
- `window`: `CompositorWindow` (id, app_id, título,
  workspace, flutuante, focada) e `WindowManagerState`
  (abre/fecha/foca/move; no máximo uma janela focada).
- `workspace`: `WorkspaceSet` com a política documentada
  no módulo — workspaces dinâmicos por saída (estilo Niri):
  um workspace vazio por saída é mantido, os demais vazios
  são podados quando deixam de ser o ativo; mover janela
  para workspace inexistente o cria; o foco de workspace
  move o foco de janela junto.
- `input`: `InputState` puro (teclas pressionadas por
  keycode evdev, modificadores, posição do ponteiro com
  clamp aos limites da saída, botões) e `CompositorInputEvent`
  (tecla/ponteiro/botão/eixo). Sem dispositivo: o backend
  libinput alimenta este modelo; os testes cobrem
  modificadores, repetição (tecla já pressionada) e clamp.
- `surface`: `SurfaceRegistry` (toplevel xdg, layer-shell,
  popup, subsuperfície; `map`/`unmap`, tamanho, escala,
  saída). Só tipos e estado — o protocolo Wayland real
  (xdg-shell/layer-shell do lado servidor) chega com o loop
  de eventos (fase futura).
- `session`: `CompositorSession` reutilizando
  `polvo-session::LogindSession` (Fase 6): id, estado,
  ativa, travada, tipo, classe. A aquisição de dispositivos
  (abrir `/dev/dri/*`, `/dev/input/*`) NÃO passa pelo
  logind aqui: vai pelo libseat (`backend::open_session`),
  que é o caminho do Smithay; o logind fica para identidade
  da sessão, bloqueio e término — sem duplicar o que a
  Fase 6 já provou.

### 2. Backend Smithay fino (código real, falha limpa sem GPU)

`backend`: cada função tenta de verdade e devolve
`Error::Compositor` quando o hardware/serviço não existe —
nunca simula sucesso:

- `probe_drm()` — abre `/dev/dri/card0..card3`, usa o crate
  `drm` (`control::Device`: `resource_handles`,
  `get_connector`, modos do conector) e devolve
  `Vec<OutputState>` reais. Sem `/dev/dri`, erro limpo.
- `open_gbm(fd)` — `gbm::Device::new` + `GbmAllocator::new`
  do Smithay (flags `RENDERING | SCANOUT`).
- `init_egl(gbm)` — `EGLDisplay::new(gbm)` (unsafe, com
  `# Safety`) + `EGLContext::new` + `GlesRenderer::new`.
  É a base de desenho futura; sem GPU, falha limpo.
- `open_session()` — `LibSeatSession::new()` (libseat).
- `open_udev(seat)` — `UdevBackend::new(seat)` (enumeração
  de GPUs por seat).
- `open_libinput(session)` — `Libinput::new_with_udev` com
  `LibinputSessionInterface` + `LibinputInputBackend::new`.
- `Backend::probe()` — agrega tudo num `ProbeReport`
  (um status por subsistema) usado pelo binário `--probe`.

O loop de eventos (calloop), o `Display` Wayland servidor
(`wayland-server`), o `DrmCompositor` por saída e o desenho
de quadros NÃO existem nesta fase: são o próximo passo
(Fase 11) e estão listados como tal em `docs/STATUS.md`.
Escrever um loop falso seria fingir um compositor.

### 3. XWayland — plano, não integração

`xwayland`: máquina de estado (`Disabled`, `Unavailable`,
`Starting`, `Ready`, `Failed`) + detecção do binário
(`Xwayland` no `PATH`) + `build_command(display)` que
monta o comando exato que o Smithay 0.7.0 usa no
`XWayland::spawn` (conferido na fonte:
`Xwayland :N -verbose -rootless -terminate -wm <fd>
-displayfd <fd> -listenfd <fd>...`, com `env_clear`
preservando só `PATH` e `XDG_RUNTIME_DIR`).

O que falta (registrado no módulo e no STATUS):

- um `DisplayHandle` (display Wayland servidor rodando) —
  `XWayland::spawn` exige um; sem loop, não há spawn real;
- o pacote `xwayland` no alvo (a confirmar no índice do
  trixie) e o `XwmHandler` (gerenciador de janelas X11:
  mapear janelas X11 para toplevels Wayland);
- a ponte de seleção/clipboard X11↔Wayland.

## O que esta fase NÃO faz

- Não há `DrmCompositor`, `DrmSurface` nem apresentação de
  quadro (só a sonda DRM e o EGL até o contexto).
- Não há protocolo Wayland servidor ativo (sem
  `wayland-server::Display` rodando): xdg-shell e
  layer-shell existem como **tipos/estado** (`surface.rs`),
  não como globais anunciados.
- Não há teste com GPU, sessão ou Niri neste host — o
  limite honesto está em `docs/STATUS.md`.

## Consequência

- O `polvo-compositor` compila e testa sem GPU; o binário
  `polvo-compositor --probe` relata cada subsistema como
  disponível/indisponível, e sem `--probe` tenta iniciar e
  falha limpo (exit 1, mensagem clara) sem GPU.
- A 1ª geração não é tocada pelo backend: nenhum módulo do
  shell/renderer depende do `polvo-compositor` nesta fase.
  A ponte é o trait `WindowManager` (ADR 0019).
