# 0022 — Quadros reais, entrada aos clientes e `wl_data_device` (Fase 12)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 11 entregou o esqueleto do compositor próprio: `DrmCompositor`
por saída que só limpava a tela (`present_empty_frame`), seat que
anunciava teclado/ponteiro sem enviar nada, grab de popup registrado
como "não implementado", `wl_data_device` ausente, notificador libseat
descartado e vblank fora do loop. A Fase 12 liga tudo isso — sem
GPU neste host, nada disso pode ser provado com quadro real
apresentado; o que se prova aqui é o caminho servidor → cliente
em testes in-process (ver STATUS.md, seção Fase 12).

## Decisões

### 1. Quadros com elementos reais e dano real

- `OutputCompositor::present_frame(renderer, elements)`: só
  apresenta quando há dano acumulado; consome o dano via
  `FrameDamage::take()` (o `DrmCompositor` decide o dano final
  com o seu `OutputDamageTracker` interno); enfileira e marca
  `Queued`; `frames_queued` conta. `present_empty_frame` virou
  delegação para ele com `&[]` (e erro "quadro vazio" se nada
  for apresentado).
- `ServerState::render_plan(output)`: ordem de empilhamento
  pura e testável — Background 0 < Bottom 1 < toplevel 2 <
  Top 3 < popup 4 < Overlay 5; desempate por id da janela
  (toplevels) ou id do registro. `render_elements` mapeia o
  plano para `WaylandSurfaceRenderElement` via `with_states` +
  `from_surface` (alfa 1, `Kind::Unspecified`), pulando
  superfícies sem buffer e avisando erro de importação.
- `present_frames()`: por saída ativa e `Idle`, só com dano
  não-vazio; pula tudo com a sessão pausada ou sem gráficos.
  `on_vblank(crtc)` acha a saída pelo CRTC e marca
  `Presented` (`acknowledge_presented`) só se estava `Queued`.
- `create_drm_compositor` agora devolve também o
  `DrmDeviceNotifier` e o CRTC (antes o notifier era descartado
  como `_notifier`); o loop o insere como fonte
  (`DrmEvent::VBlank(crtc) => on_vblank(crtc)`).
- `FrameDamage::mark_full()` (novo): `force_full_damage`
  antes só adicionava um retângulo gigante — e o `add()` só
  vira dano total no teto de 32 retângulos, então o teste
  `force_full_damage_marks_full` falhava. Agora o dano total
  é marcado de verdade; a retomada da sessão (libseat)
  força dano total em todas as saídas.

### 2. Teclado e ponteiro aos clientes focados

- `send_key(code, state)`: o código é o **evdev** (como vem
  do libinput); passa `Keycode::new(code + 8)` ao
  `KeyboardHandle::input` — o `Keycode` do Smithay é o do
  xkbcommon (evdev + 8, é o que o keymap entende) e o fio
  Wayland carrega o código evdev (o cliente soma 8 para o
  xkb). Verificado ao vivo no teste: enviar evdev 30 chega
  ao cliente como 30 (o teste anterior esperava 38 e falhou
  com 22 — a convenção estava invertida; ver o comentário
  em `send_key`).
- `send_pointer_motion/button/axis`: `surface_at` faz o
  hit-test no plano de render (ordem de empilhamento,
  escala da saída); o foco de ponteiro segue a superfície
  sob o cursor; `sync_focus()` (chamado no tick de 16 ms)
  só reenvia motion quando a superfície sob o cursor muda
  (sem spam de motion a 60 Hz).
- Detalhe do Smithay encontrado nos testes: o primeiro
  motion sobre uma superfície nova só gera `enter` (o
  `motion` só é enviado quando o foco se mantém) — o teste
  move o ponteiro duas vezes para provar enter + motion.
- `refresh_keyboard_focus()`: foco consistente com o modelo
  de janelas (`focused_window_surface()`); `set_focus` só
  envia leave/enter quando o foco muda de fato.

### 3. Grab de popup e `wl_data_device`

- `XdgShellHandler::grab`: raiz real do popup
  (`popup_root`, até 16 níveis — evita o panic do assert
  do `grab_popup` com raiz errada), `PopupManager::grab_popup`,
  `PopupKeyboardGrab` + `PopupPointerGrab` no seat.
  Detalhe do Smithay encontrado nos testes: o grab sozinho
  NÃO move o foco — o `PopupKeyboardGrab::set_focus` ignora
  mudanças de foco enquanto ativo (só move no próximo
  `input`); o compositor foca o popup explicitamente após
  o grab (o grab aceita porque o foco é o próprio popup).
  O clique fora dispensa o popup **só quando muda de
  cliente** (regra do `PopupPointerGrab::button`) — o teste
  usa um segundo cliente para provar a dispensa.
- `wl_data_device`: `DataDeviceState` + `delegate_data_device!`;
  `SelectionHandler::new_selection` registra os MIME types
  em `self.selection`; `SeatHandler::focus_changed` chama
  `set_data_device_focus` com o cliente da superfície focada
  (é assim que a oferta chega ao cliente focado); `ClientDndGrabHandler`
  marca `dnd_active` em `started`/`dropped` (o grab de DnD
  iniciado pelo cliente é criado internamente pelo módulo
  data-device do Smithay — `DnDGrab::new_pointer` é
  `pub(crate)`); `ServerDndGrabHandler` vazio (o compositor
  nunca inicia DnD por conta própria). O teste prova a volta
  completa: A oferece `text/plain` → B (focado) recebe a
  oferta e o `selection` → B lê `"ola"` escrito por A.
- O que falta (documentado, não escondido): o compositor
  nunca define a sua própria seleção (`send_selection` só
  registra); não há DnD iniciado pelo servidor (arrastar da
  grade/dock para o cliente); não há clipboard X11 ↔ Wayland
  (ver ADR 0023).

### 4. Notificador libseat no loop

- `LocalSession::new` mantém o notificador (antes descartado
  como `_notifier`) e o insere no loop: `ActivateSession` →
  `set_session_active(true)` (força dano total),
  `PauseSession` → `set_session_active(false)` (o
  `present_frames` passa a devolver 0). `set_session_active`
  é idempotente (não conta evento repetido).

## Consequências

- `server.rs` cresceu (render, entrada, data device) — o
  próximo passo de organização é quebrar o `ServerState`
  em módulos quando a Fase 13 tocar nele.
- `test_client.rs` virou um cliente Wayland quase completo
  para testes (teclado, ponteiro, data device, popup,
  positioner, layer-shell) — reutilizável nas próximas fases.
- Testes novos (Fase 12): 15 no total (6 no servidor, 2 na
  sessão local, 2 no `drm_output`, 4 no `x11_grab`, 1 de
  geometria no `window`) — o crate foi de 57 para 72 testes
  (ver STATUS.md para os números finais do workspace).

## Limite honesto

- Nenhum quadro real foi apresentado neste host (sem GPU):
  `present_frame`/`render_elements`/`on_vblank` só existem
  como caminho de código testado em estado (máquina de
  quadros, dano, plano de render) — a apresentação de fato
  só será provada no alvo.
- Nenhum evento libinput real foi entregue (o libinput no
  loop despacha sem dispositivos); o caminho
  libinput → modelo → cliente é o mesmo código, mas sem
  evento real.
- O clipboard/DnD foi provado entre dois clientes de teste
  in-process; nenhum aplicativo real (ex.: Firefox) colou
  ou arrastou nada ainda.
