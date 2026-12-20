# 0010 — Fase 5: xkbcommon, SVG (resvg), PipeWire e loop por poll de fds

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 5 resolve três pendências da Fase 4 (tradução
  de teclas ABNT2, ícones SVG) e o loop ocioso de 16 ms, além da
  integração de áudio. Tudo precisa caber no MSRV 1.75 e no Rust
  1.85.1 do Debian 13, e falhar limpo sem o hardware/serviço.

## Decisões

### 1. Teclado: xkbcommon 0.9.0 (bindings do libxkbcommon do sistema)

- `xkbcommon 0.9.0` (MIT; sem `rust-version` declarado — verificado
  empiricamente com Rust 1.85.1, ver STATUS). Liga o
  `libxkbcommon` 1.6.0, cuja dev lib já estava instalada na Fase 2
  (ver auditoria). Sem dependência nova de sistema.
- O keymap chega pelo evento `Keymap` do `wl_keyboard` (fd com a
  string do keymap, formato `XkbV1`); `polvo-wayland` lê o fd e
  guarda a string, e `polvo-shell::keys::XkbTranslator` cria
  `xkb::Keymap` + `xkb::State` a partir dela. Keycode evdev + 8
  (convenção xkb). `key_get_one_sym` resolve teclas especiais.
  **Dead keys NÃO são compostas pelo `key_get_utf8`** (o teste
  ABNT2 provou: ele devolve string vazia para a tecla morta e
  o caractere puro para a seguinte) — a composição é do
  **compose state** do xkbcommon (`xkb::compose::State`, tabela
  do locale do processo: `LC_ALL`/`LC_CTYPE`/`LANG`, fallback
  `en_US.UTF-8`): a tecla morta alimenta a sequência
  (`Composing`, nada a digitar) e a seguinte completa
  (`Composed`, `´` + `a` → `á`). Sem arquivo Compose, as dead
  keys não compõem (a tecla morta vira `None`, a seguinte sai
  pura) — nunca quebra a digitação. Sem keymap (ou keymap
  inválido), o tradutor cai para a tabela US da Fase 4.
  O estado xkb é alimentado com cada evento de tecla
  (`State::update_key`) para saber que o Shift está seguro
  quando a próxima tecla chega, sem depender da ordem do
  evento `Modifiers` do compositor (que também atualiza o
  estado, com as máscaras absolutas).
- Alternativa rejeitada: manter só a tabela própria — ela não
  cobre ABNT2 (`ç`), dead keys nem layouts não-US; o usuário
  usa teclado ABNT2.

### 2. Ícones SVG: resvg 0.45.1 (pin `=`), puro Rust

- `resvg =0.45.1` (`rust-version = "1.67.1"`, Apache-2.0 OR MIT;
  pin com `=` para travar a linha 0.45, cuja MSRV cabe no
  workspace). Renderiza SVG para `tiny-skia::Pixmap` (RGBA8) e
  o `polvo-apps::icons` converte para `polvo_renderer::Image` —
  o mesmo tipo do PNG, sem mudar o shell.
- Features padrão (`text`, `system-fonts`, `memmap-fonts`,
  `raster-images`): ícones podem conter `<text>` e imagens
  raster embutidas; o `fontdb` já é dependência transitiva via
  cosmic-text, então não há custo novo relevante.
- Alternativas avaliadas e rejeitadas:
  - `librsvg` (FFI ao GNOME): pilha pesada (cairo, gdk-pixbuf,
    pango), contra a meta de leveza; exigiria dev libs novas.
  - `usvg` + `tiny-skia` na mão: é exatamente o que o resvg
    faz — reimplementar o loop de render sem ganho.
  - `svg` (só parse, sem raster): não desenha nada; o shell
    continuaria sem o ícone.
- Limite: SVG com animação, script ou filtro exótico renderiza
  estático ou falha e cai no fallback de inicial (o resvg não
  anima nem executa script — comportamento documentado).

### 3. Áudio: pipewire 0.8.0; Pulse como fallback NÃO implementado

- `pipewire 0.8.0` (`rust-version = "1.65"`, MIT; bindings do
  `libpipewire-0.3`, dev lib instalada na Fase 2). Cliente
  nativo: `MainLoop` + `Context` + `Core` + `Registry`,
  dirigido por `LoopRef::iterate` com timeout (sem thread e
  sem `run()` bloqueante). Sinks são nós `Audio/Sink`;
  volume/mudo vêm do param `SPA_PARAM_Props`
  (`SPA_TYPE_OBJECT_Props`): `SPA_PROP_channelVolumes`
  (0x10007) e `SPA_PROP_mute` (0x10003) — valores conferidos
  contra `/usr/include/spa-0.2/spa/param/props.h` instalado
  (o libspa 0.8 não exporta essas constantes em Rust). Volumes
  são **lineares** (0.0 silêncio, 1.0 sem atenuação), como o
  PipeWire define; nenhum mapeamento cúbico é inventado — a UI
  mostra % linear. O sink padrão vem do metadata `default`
  (`default.audio.sink`); sem metadata, usa o primeiro sink.
- **PulseAudio: fallback não implementado nesta fase (lacuna
  registrada).** O `libpulse-binding` exige `libpulse-dev` em
  tempo de build e ele **não está instalado neste host** (só o
  runtime `libpulse0`); instalar está fora da autorização
  desta tarefa. FFI cru ao `libpulse.so.0` por dlopen foi
  considerado e recusado: seria ~250 linhas de `unsafe` com
  callbacks sem nenhum servidor Pulse aqui para verificar —
  código não-verificado contra a regra do projeto. No alvo
  (Polvo OS) o PipeWire roda com `pipewire-pulse`, então
  clientes Pulse falam com o PipeWire pelo caminho primário. O
  módulo detecta o servidor Pulse (socket `pulse/native`) e
  informa `backend: Pulse` com `set_volume` retornando
  `Unsupported` honesto. Reavaliar na Fase 6 se houver
  `libpulse-dev` no alvo.
- Sem servidor de áudio, tudo é `Unavailable` (o painel já
  mostrava "sem som" na Fase 4; agora com volume real quando
  houver servidor).

### 4. Loop principal por poll de fds (substitui o sleep de 16 ms)

- `libc 0.2` (`rust-version 1.63`, MIT OR Apache-2.0) só para
  `poll(2)`/`pipe2(2)`. O `polvo-wayland::Client` ganha
  `prepare_read()` / `poll_fd()` / `read_events()` sobre a API
  do `wayland-client` 0.31 (`Connection::prepare_read`,
  `ReadEventsGuard::connection_fd/read`, `Connection: AsFd`).
  `read_events` é função associada (sem `&self`): o guard já
  toma o `&Client` emprestado, e pedir `&mut self` impediria
  o chamador de passar o guard. O loop do shell
  (`shell_run.rs`) cria o guard **antes** do poll (exigência
  documentada do wayland-client), espera num único `poll()`
  pelos fds do painel/dock/overlay + o self-pipe do watcher
  D-Bus, lê e despacha. Timeout máximo de 1 s para o relógio
  do painel. Redesenho continua só-quando-sujo. Guard `None`
  (eventos enfileirados) = poll com timeout 0, sem bloquear.
- **Correção de bug real da Fase 4, encontrada ao implementar
  isto:** o loop da Fase 4 chamava só `dispatch_pending()`,
  que **não lê o socket Wayland**. Conferido na fonte do
  `wayland-backend` 0.3.17: `dispatch_inner_queue` (backend
  `system`, o usado aqui) chama `wl_display_dispatch_queue_pending`
  — só despacha o que já foi lido; a leitura só acontece em
  `ReadEventsGuard::read` (`wl_display_read_events`). Na
  prática, numa sessão real, o shell da Fase 4 nunca receberia
  eventos de ponteiro/teclado. O loop por poll corrige isso
  (prepare_read → poll → read → dispatch_pending). Sem sessão
  aqui, a correção é provada por construção + teste do
  mecanismo de poll com pipe (`shell_run::tests::poll_wakes_on_pipe_write`:
  o `poll()` acorda com escrita no pipe e expira com timeout
  sem escrita) — o comportamento do socket real só será
  provado no alvo.

## Consequências

- MSRV 1.75 preservado; build+teste+clippy verificados com
  Rust 1.85.1 (ver STATUS).
- `polvo-system` cresce: `dbus`, `network`, `bluetooth`,
  `audio`, `power`, `polkit`, `watcher`.
- `polvo-shell::keys` ganha `XkbTranslator` (opcional, com
  fallback para a tabela US); `polvo-wayland` ganha o evento
  `Keymap` e os métodos de poll; `polvo-apps::icons` ganha
  `decode_svg` e o `IconCache` tenta PNG e depois SVG.
- Quick settings deixa de ser placeholder: mostra os estados
  reais (Wi-Fi/SSID, Bluetooth, volume, bateria, perfil de
  energia) ou "indisponível" quando o serviço não existe.
