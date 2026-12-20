# 0020 — Loop de eventos, display servidor, DrmCompositor, libinput e sessão local (Fase 11)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 10 deixou o compositor próprio como modelo puro
(`Compositor`, `LocalWindowManager`) e sondas pontuais de
backend (DRM/GBM/EGL/libinput/udev/libseat). A Fase 11 liga
tudo em operação contínua: um loop de eventos, um display
Wayland servidor, apresentação de quadros por saída, entrada
libinput dentro do loop e o shell rodando sobre o
`LocalWindowManager` numa sessão local.

## Decisões

### 1. Loop com o calloop direto, não via Smithay

O `CompositorLoop<D>` (`crates/polvo-compositor/src/event_loop.rs`)
embrulha o `EventLoop` do calloop 0.14.4 (o mesmo do Smithay,
pin com `=` — a 0.14.5 exige Rust 1.86; ver ADR 0017). A
feature `signals` do calloop é habilitada na dependência do
workspace (`calloop = { version = "=0.14.4", features =
["signals"] }`): o Smithay não a habilita para nós, e o loop
precisa de SIGINT/SIGTERM (`insert_signals` → `LoopSignal::stop`).

O dado do loop é o `ServerState` (o estado do servidor detém
o modelo, o shell e o XWayland). `dispatch`/`run` recebem
`&mut D`; os timers recebem `FnMut(&mut D)`.

### 2. Display servidor com os handlers do Smithay

O `ServerState` (`server.rs`) cria os globais `wl_compositor`,
`xdg_wm_base`, `zwlr_layer_shell_v1`, `wl_seat` ("seat0",
teclado + ponteiro), `wl_shm` (Argb8888/Xrgb8888),
`wl_output` (um por saída do modelo, via `sync_outputs`) e
`zwp_xwayland_shell_v1`. Cada superfície criada por um cliente
é registrada no `SurfaceRegistry` e cada toplevel abre uma
janela no modelo; o `commit` com buffer shm mapeia a superfície
com o tamanho do buffer, na saída primária. `BufferHandler`
(`buffer_destroyed`) desmapeia a superfície quando o buffer
morre.

O `DrmDeviceNotifier`/vblank NÃO é ligado ao loop nesta fase:
o `OutputCompositor` tem máquina de estados e dano acumulado,
mas `frame_presented` é manual. O dano final por quadro é do
`OutputDamageTracker` interno do Smithay, não do nosso.

### 3. `DrmCompositor` por saída, em caixa

O `OutputCompositor` (`drm_output.rs`) tem os estados
`Unavailable` / `Pending` / `Active`, com
`GbmDrmCompositor = DrmCompositor<GbmAllocator, GbmFramebufferExporter, (), DrmDeviceFd>`.
O `DrmCompositor` é ordens de magnitude maior que as outras
variantes do enum: o clippy (`large_enum_variant`) exige
`Box<GbmDrmCompositor>` na variante `Active` (não é
`#[allow]`, é a correção pedida pelo lint).

`present_empty_frame` renderiza um quadro vazio (só a cor de
fundo opaca, sem elementos de superfície ainda) com
`render_frame` + `queue_frame`. `create_drm_compositor` faz
o caminho completo (DRM → GBM → EGL → GLES → `DrmCompositor`)
e falha limpo sem GPU.

### 4. libinput dentro do loop, traduzido para os eventos internos

`insert_libinput_source` (`input_loop.rs`) insere o backend
libinput no loop; cada evento vira `CompositorInputEvent`
(teclado, movimento relativo/absoluto, botão, eixo) e é aplicado
ao modelo (`InputState`). Gestos, toque, tablet, switch e
dispositivos são ignorados (não inventados). A tradução é
provada com um backend falso; nenhum evento libinput real
chegou neste host.

### 5. Sessão local: display dentro do loop + shell no mesmo modelo

A `LocalSession` (`local_session.rs`) move o `Display` para
dentro do loop como fonte `Generic` (nível), cria o socket de
escuta (best-effort, sem `XDG_RUNTIME_DIR` não há socket),
insere o libinput, os sinais e um timer de 16 ms que roda o
`tick` do shell. O shell roda no mesmo processo, sobre o
`LocalWindowManager` do mesmo `Rc<RefCell<Compositor>>` que o
servidor alimenta — é a sessão local de ponta a ponta sem GPU.

O `Generic` entrega o display embrulhado em `NoIoDrop`
(sem acesso mutável direto, para não soltá-lo enquanto
registrado). O `get_mut` é `unsafe` e é usado com a
justificativa registrada no código: o display pertence à fonte
e o callback não o move nem solta — é o padrão do próprio
Smithay/anvil.

### 6. `output_manager_state` com `#[allow(dead_code)]` justificado

O campo existe para manter o global `zxdg_output_manager_v1`
registrado enquanto o servidor viver; soltá-lo desregistraria
o protocolo. Ele não é lido por nenhum método (os demais
`*_state` são lidos pelas macros `delegate_*`, este não é).
O `#[allow]` carrega a justificativa no comentário do campo,
conforme a regra da tarefa (não silenciar sem justificativa).

### 7. `rename_window`/`set_window_floating` emitem evento (bug achado na Fase 11)

O app_id/título chegam DEPOIS da abertura no caso normal do
xdg-shell (o cliente os define após criar o toplevel), e o
shell só aprende da janela pelos eventos. `rename_window`
mudava o modelo sem emitir nada: o teste de integração da
sessão falhou ("o shell não viu a janela") porque o shell
tinha a janela com app_id `None`. Agora `rename_window` e
`set_window_floating` emitem `WindowOpenedOrChanged` com a
janela atualizada (+ `WindowsChanged`), no mesmo padrão do
`open_window`. Teste de regressão:
`compositor::tests::rename_window_emits_event_with_new_identity`.

## Consequências

- `polvo-compositor --local-session` sobe a sessão local e
  roda até SIGINT/SIGTERM; sem GPU, sem saídas e sem quadros.
- O comportamento padrão do binário não muda (sem argumento:
  tenta iniciar a base e falha limpo sem GPU, exit 1).
- A 1ª geração (shell sobre Niri) não muda: o shell sobre o
  `LocalWindowManager` só existe na sessão local do binário
  `polvo-compositor`.

## Limite honesto

- Nenhum quadro real apresentado; `present_empty_frame` só
  limpa a tela; vblank não ligado ao loop.
- O seat anuncia teclado+ponteiro, mas as teclas/ponteiro NÃO
  são enviados aos clientes focados nesta fase.
- Grab de popup não honrado; `reposition_request` só confirma
  a posição atual; buffers dmabuf não mapeiam tamanho (só no
  caminho do renderer).
- O notifier da sessão libseat não é ligado ao loop (sem ele,
  não se sabe quando o seat pausa/retoma).
- Tudo acima só é provado no alvo (ISO/hardware real).
