# STATUS — Polvo Desktop

Atualizado: 2026-12-20 -03 (etapa visual 2 — ADR 0054
e seção no fim deste arquivo; antes: tema visual do
mockup ADR 0053, antes: tela de
bloqueio real com relógio + dmabuf ADR 0052, animações
ADR 0051,
workspaces dinâmicos/overview IPC ADR 0050, layout
flutuante/snap/atalhos ADR 0048 e protocolos ADR 0049;
código-fonte
publicado em https://github.com/polvolunarck/polvo-desktop;
Fase 36 fechada na VM e Fase 37 preparada localmente,
ainda não enviada. Histórico das fases anteriores
preservado abaixo).

## Fase atual

**Fase 0 — CONCLUÍDA.** Auditoria em
`docs/architecture/initial-audit.md`.

**Fase 1 — CONCLUÍDA.** Compilação OK, testes aprovados,
`cargo clippy -- -D warnings` sem erros e `cargo fmt --check`
limpo, `Cargo.lock` gerado.

**Fase 2 — PARCIALMENTE CONCLUÍDA.** Cliente Wayland real
implementado, compilado, linkado contra as libs do sistema e com
testes sem sessão aprovados (ver "Evidência" abaixo). O critério
"uma superfície gráfica própria funcionando no Linux real" **não
foi atingido aqui**: sem GPU, sessão Wayland ou Niri neste host, a
prova de superfície real só acontece na ISO do Polvo OS / máquina
com sessão Wayland. Nada aqui afirma que foi testado no Niri.
**Fase 4 adicionou** `present_shm` (apresentação por software) e
ponteiros brutos para o GLES — também não provados aqui.

**Fase 3 — CONCLUÍDA com limite honesto.** Abstração de
renderização, backend por software completo, backend GLES2
implementado (compila e linka), motor de texto real, animações,
HiDPI, dano parcial e benchmarks iniciais — tudo com testes
aprovados. O que **não** foi provado aqui: desenhar um quadro
GLES numa superfície real (sem GPU neste host). Ver "Limite
honesto da Fase 3" abaixo.

**Fase 4 — CONCLUÍDA com limite honesto.** Shell inicial
implementado (painel, dock, overview, grade, busca global,
configurações rápidas como placeholder honesto), IPC real do
Niri, catálogo `.desktop` real com busca e lançamento, e loop
de apresentação (GLES com fallback software + shm) — tudo com
testes sem sessão aprovados (ver "Evidência"). O que **não** foi
provado aqui: nenhuma superfície foi desenhada/apresentada e
nenhum evento real do Niri foi recebido (sem GPU, sessão
Wayland ou Niri neste host). Ver "Limite honesto da Fase 4".

**Fase 5 — CONCLUÍDA com limite honesto.** Integração Linux
implementada (NetworkManager, BlueZ, PipeWire, UPower, Polkit
via D-Bus com zbus; xkbcommon para teclas ABNT2; SVG com resvg;
loop principal por poll de fds; quick settings com valores
reais) — tudo com testes sem serviços reais aprovados (ver
"Evidência"). O que **não** foi provado aqui: nenhuma
integração com serviço real (sem barramento do sistema, sem
NM/BlueZ/UPower/PipeWire rodando neste host), nenhuma tecla
real do compositor e nenhum evento Wayland real. Ver "Limite
honesto da Fase 5".

**Fase 6 — CONCLUÍDA com limite honesto.** Apps e experiência:
`polvo-settings` como CLI real, quick settings com toggles
funcionais, central de notificações (protocolo freedesktop),
tela de bloqueio via logind, temas/acento, gerenciamento de
sessão (logind + logout pelo Niri) — tudo com testes sem
serviços reais aprovados (ver "Evidência"). O que **não** foi
provado aqui: nenhum toggle falou com o serviço real, nenhuma
notificação real de app chegou, e o fluxo bloquear →
desbloquear nunca falou com o logind real (sem barramento do
sistema, sem NM/BlueZ/PipeWire/UPower/logind neste host). Ver
"Limite honesto da Fase 6".

**Fase 7 — CONCLUÍDA com limite honesto.** Compatibilidade:
inventário real de apps deste host (`.desktop`, lançamento,
ícones, busca), notificações no barramento privado, portal/
clipboard/DnD/XWayland/suspensão verificados como ausentes ou
não implementados (sem fingir), escala fracionária
(`wp_fractional_scale_v1` + `wp_viewporter`) e multi-monitor
(saída primária determinística, refresh de escala) implementados
com testes de máquina de estado — tudo com testes aprovados
(ver "Evidência"). O que **não** foi provado aqui: nenhum
evento `preferred_scale` real, nenhum quadro apresentado, nenhum
monitor real (sem GPU, sessão Wayland ou Niri neste host). Ver
"Limite honesto da Fase 7".

**Fase 8 — CONCLUÍDA com limite honesto.** Otimização medida
(cache de sprites de sombra: grade 29,1 → 11,9 ms/quadro no
software, 0 alocações/quadro mantido; sessão longa simulada sem
vazamento; startup dos binários medido) e estabilidade testada
(reconexão IPC contra socket real, com correção de um bug real
de perda de eventos no EOF; falhas de serviços sem pânico) —
tudo com testes aprovados (ver "Evidência" e
`docs/benchmarks/fase8.md`). O que **não** foi provado aqui:
nenhum quadro GLES, nenhuma sessão real, nenhuma sessão longa
real com serviços — só no alvo. Ver "Limite honesto da Fase 8".

**Fase 9 — CONCLUÍDA com limite honesto.** Empacotamento:
`.deb` `polvo-desktop_0.1.0-1_amd64.deb` (4.987.932 bytes,
Installed-Size 19.977 KiB) montado com `dpkg-deb --build` a
partir dos binários release (Rust 1.85.1, o do Debian 13) +
arquivos de `packaging/`; dependências runtime verificadas nome
a nome no índice do trixie (`ldd` + `packages.debian.org`);
sessão Wayland "Polvo Desktop" (lançador + `niri-polvo.kdl` +
`polvo.desktop`); instalação real provada num chroot Debian 13
isolado (debootstrap minbase + `dpkg -i` com o fecho de
dependências do trixie) e remoção limpa. O que **não** foi
provado aqui: nenhum login gráfico real (LightDM + Niri +
polvo-shell visível), nenhum quadro desenhado — só no alvo
(ISO do Polvo OS / hardware real). Ver "Limite honesto da
Fase 9" e a ADR 0016.

**Fase 10 — CONCLUÍDA com limite honesto.** Preparação do
compositor próprio: novo crate `polvo-compositor` (Smithay
0.7.0, pin `=`; edition 2021, rust-version 1.80.1 — cabe no
Rust 1.85.1 do Debian 13), backend mínimo real (sonda DRM/KMS
via crate `drm`, GBM, EGL + GlesRenderer do Smithay, libinput,
libseat, udev), modelo de estado puro testado (outputs, janelas,
workspaces com política documentada, entrada, superfícies,
sessão via logind da Fase 6, XWayland como plano), binário
`polvo-compositor --probe` e abstração `WindowManager` (ADR
0019) com `LocalWindowManager` provando que o shell roda contra
o compositor próprio sem reescrever a lógica do `Shell`. A 1ª
geração (shell sobre Niri) continua intacta e padrão. O que
**não** foi provado aqui: nenhum quadro do compositor próprio,
nenhum display Wayland servidor, nenhuma sessão real — só no
alvo (ISO do Polvo OS / hardware real). Ver "Limite honesto da
Fase 10" e as ADRs 0017–0019.

**Fase 11 — CONCLUÍDA com limite honesto.** Loop de eventos
com calloop 0.14.4, display Wayland servidor com xdg-shell +
layer-shell, `DrmCompositor` por saída (com
`present_empty_frame` como placeholder — só limpa a tela),
libinput no loop, feature `xwayland` do Smithay, shell sobre
`LocalWindowManager` numa sessão local (`--local-session`),
`encoding_rs` pinado em 0.8.35, 332 testes aprovados. O que
**não** foi provado aqui: nenhum quadro real apresentado,
nenhum evento libinput real, nenhuma janela X11 real, nenhuma
sessão gráfica real — só no alvo. Ver "Limite honesto da
Fase 11" e as ADRs 0020–0021.

**Fase 12 — CONCLUÍDA com limite honesto.** Compositor
próprio: quadros com elementos de superfície reais
(`present_frame` com dano real, `render_plan` por camada,
vblank/`DrmDeviceNotifier` no loop); teclado e ponteiro
enviados aos clientes focados (foco consistente com o modelo
de janelas); grab de popup honrado e `wl_data_device`
(clipboard/drag-and-drop) no compositor; notificador libseat
no loop (pausa/retoma a apresentação); geometria X11 de
verdade (mover/redimensionar com grab do ponteiro) e pacote
`xwayland` 2:24.1.6-1 no Trixie; sessão "Polvo Desktop
(compositor próprio)" preparada no LightDM (não é o padrão,
não remove Niri/Polvo Desktop/GNOME). 347 testes aprovados
(nas duas toolchains, 1.100.1 e 1.85.1), clippy e fmt limpos.
O que **não** foi provado aqui: nenhum quadro real
apresentado (sem GPU), nenhum evento libinput real, nenhuma
janela X11 real, nenhuma sessão gráfica real — só no alvo
(ISO do Polvo OS / hardware real). Ver "Limite honesto da
Fase 12" e as ADRs 0022–0023.

**Fase 13 — CONCLUÍDA com limite honesto.** Prova no alvo
(VM QEMU com `virtio-gpu-pci`, ISO #82 do Polvo OS, sem
rebuild da ISO — o `.deb` novo foi transferido por disco FAT
anexado e instalado com `dpkg` no guest; 6 ciclos de VM,
tentativas 2–6 com evidência em
`docs/evidence/fase13/fatlogs*`): sessão local do compositor
próprio sobe e sai limpa por SIGTERM (3× reproduzido);
`--probe` mostra DRM/GBM/EGL/libseat/udev/libinput
disponíveis em `/dev/dri/card0` (virtio-gpu); CRTC do
conector `card0-Virtual-1` habilitado (`status: connected`,
`enabled: enabled` no sysfs); loop saudável e ocioso (thread
principal em `do_epoll_wait`, sem wchan anômalo); clientes
Wayland reais conectam e ficam vivos por minutos (`foot`,
2 instâncias, handshake completo com `wl_output` +
`configure`); Firefox ESR roda sob XWayland `:0` (processo
principal + content processes, 2× reproduzido) com o
compositor aceitando a conexão do XWayland (fds 35 → 43+);
`wl-copy` completa o roundtrip de `set_selection` (rc=0).
347 testes aprovados (nas duas toolchains), clippy e fmt
limpos (idem Fase 12 — nenhum código mudou; a fase foi só
prova). O que **não** foi provado: nenhum quadro com
conteúdo foi visto (o screendump do QEMU congela quando o
compositor assume o DRM); nenhuma tecla chegou a um cliente
(3 testes cegos sem efeito); `wl-paste` nunca recebeu a
seleção (timeout 15 s — clientes sem foco são negados pelo
gate de foco do Smithay, por desenho); DnD iniciado pelo
servidor, ponte X11 ↔ Wayland e login gráfico na sessão do
compositor próprio continuam sem prova. Ver "Limite honesto
da Fase 13" e a ADR 0024.

**Fase 14 — CONCLUÍDA COM LIMITE HONESTO (quadro com conteúdo
NÃO provado — DRM master bloqueado na VM).** Logger no binário
(`polvo_core::init_logging`, filtro padrão `info`, `RUST_LOG`
para subir para `debug`) + contador de quadros (`FrameStats`:
enfileirados/apresentados/vblanks/dano/vazios/falhas, com
arquivo de estado em
`$XDG_RUNTIME_DIR/polvo-compositor-frames.txt` ou
`/tmp/polvo-compositor-frames.txt`, reescrito a cada quadro e
vblank) + logs de mudança de foco de teclado (`info`) e de
tecla (`debug`). O contador FUNCIONA e provou a falha: em 7
ciclos de VM, `presented=0`, `vblanks=0` e `failed_frames`
388–8.158 por ciclo — o `DrmCompositor` nunca foi criado
(`Unable to become drm master` + `Permission denied` no
teste atômico). Descartados com evidência: Niri remanescente
(morto, `fuser` vazio), fd só-leitura (corrigido para O_RDWR
— não resolveu), falta de privilégio (nem como root resolveu),
arranque manual no tty2 (o login gráfico via LightDM falhou
igual) e tempo de espera. Correção aplicada: O_RDWR no
DRM/GBM/EGL + contagem honesta (`X ativo(s) de Y` — a Fase 13
lia o total "1" como modeset provado, mas o total conta
falhas; **a Fase 13 nunca provou DRM master/modeset**).
`.deb` final 7.924.216 bytes, SHA256 `b49d941b…`
(polvo-compositor 11.990.336 bytes). 353 testes aprovados
(nas duas toolchains: 1.100.1 e 1.85.1), clippy e fmt limpos.
**Tarefa 5 (polvo-shell sob o Niri) — RESOLVIDA em duas
causas:** (1) bug nosso, config KDL com comentários `#`
(desde a Fase 9) → corrigido para `//` e VERIFICADO na VM
(config carrega, `spawn-at-startup` roda: swaybg/mako/
nm-applet vivos); (2) Niri sem saídas na VM (rejeita
renderizador por software, sem opção de config; virgl
impossível neste host sem `/dev/dri`) — só no hardware real.
**Login gráfico — PARCIALMENTE PROVADO:** o LightDM autologin
sobe a sessão do compositor (socket `wayland-1`, foot
conectou), mas sem DrmCompositor não há conteúdo nem entrada.
**NÃO provado:** quadro com conteúdo, tecla em cliente real,
clipboard entre clientes reais, DnD iniciado pelo servidor
(não implementado), ponte X11 ↔ Wayland (não implementada).
Ver ADRs 0025/0026/0027 e `docs/evidence/fase14/` (ciclos
1–7, harness com `run`, `run-root`, `lightdm-compositor`).
**Próximo (Fase 15):** o compositor assumir o VT
corretamente (KD_GRAPHICS + sessão ativa via libseat, DRM
pela sessão — `TakeDevice`) e/ou VM com virgl / hardware
real; a release oficial v0.1 continua protegida (próximos
builds na v0.2-candidate).

## Fase 15 — Assumir o VT e abrir o DRM pela sessão (CONCLUÍDA COM LIMITE HONESTO, 2026-12-09/10)

Autorizada pelo usuário 2026-12-09 19:47 -03. Dois ciclos de VM
(ISO #82, virtio-gpu sem virgl, TCG). ADRs 0028/0029; evidência
em `docs/evidence/fase15/` (ciclos c1, c2).

**Implementado:** `crates/polvo-compositor/src/vt.rs` (novo —
`VtHandle::acquire`, KD_GRAPHICS via ioctl, restaura KD_TEXT no
`Drop`); DRM aberto pela sessão (`TakeDevice`, `open_drm_via_session`);
libinput com `udev_assign_seat` (achado da referência anvil — as
Fases 13/14 nunca chamaram isto, por isso nenhum dispositivo de
entrada chegava); `libc` movido para dependencies.

**Ciclo 1 — PROVADO:** VT gráfico assumido; TakeDevice abre o DRM;
libinput entrega dispositivos e teclas; foco chega ao foot.
**NÃO provado no Ciclo 1:** DrmCompositor — a 2ª abertura do DRM
falhava com EAGAIN; tecla executada — bug real achado: o
`key_code()` do Smithay já é xkb (evdev+8) e o código somava 8 de
novo (`send_key`), então o foot recebia evdev+8 ('c' virava
RSHIFT, Enter virava J). O mock de teste não replicava o +8 e
escondia o bug. Ver `docs/evidence/fase15/c1/DIAGNOSIS.md`.

**Ciclo 2 — PROVADO (o objetivo central da fase):** com o fd único
do DRM compartilhado (abertura única + `dup` para EGL e
DrmCompositor) e o keycode normalizado na borda, o DrmCompositor
foi criado (`1 ativo(s) de 1`), modeset real 1280x800@75 (atomic
commit, crtc 36, plane 32) e **quadros apresentados: presented=2,
vblanks=2, failed=0**. Aviso não fatal: `Unable to become drm
master, assuming unprivileged mode`. Teclas chegam ao foot com os
códigos certos (provado pelo WAYLAND_DEBUG do foot: keymap, enter,
147 key events). Ver `docs/evidence/fase15/c2/DIAGNOSIS.md`.

**Limite honesto da Fase 15 — NÃO provado:** a janela do foot não
aparece (tela preta; só 2 quadros, só o primeiro buffer de cada
superfície nova produz um quadro; `wl_callback.done` nunca enviado
ao foot); tecla executada pelo shell do foot; clipboard (OSC 52 →
colar); login gráfico na sessão do compositor; Firefox sob XWayland
(cai para X11, sem janela visível). Hipóteses para o Ciclo 3:
dano/render travam após o primeiro mapa (instrumentar o `commit`
e o `render_plan`), falta `SubcompositorHandler` (subsurfaces do
foot ignoradas), foot represado sem o frame callback. `.deb`
final 7.936.418 bytes, SHA256 `3667b635…` (polvo-compositor
12.018.800 bytes). 359 testes aprovados (nas duas toolchains:
1.100.1 e 1.85.1), clippy e fmt limpos. **Próximo (Ciclo 3 /
Fase 16):** instrumentar commit/render, registrar subsurfaces,
provar janela visível + tecla executada + clipboard.

## Fase 16 — Ciclo 3: causas raiz da tela preta e do foot travado (CICLO 3 CONCLUÍDO, 2026-12-10)

Autorizada pelo usuário 2026-12-09 21:53 -03. ADRs 0030/0031/0032/0033;
harness em `docs/evidence/fase16/` (ciclo em `c3/DIAGNOSIS.md`).

**Causas raiz encontradas com evidência (não por palpite):**

1. **Tela preta — faltava o `on_commit_buffer_handler`.** O
   servidor nunca registrava o hook do Smithay: sem o
   `RendererSurfaceState`, o `import_surface` não importa
   buffer nenhum e o `WaylandSurfaceRenderElement::from_surface`
   devolve `Ok(None)` para TODAS as superfícies — em silêncio
   (só o `Err` era logado). O `DrmCompositor` apresentava só a
   cor de fundo (preto) e o contador marcava o quadro como
   apresentado. É a hipótese (c) do Ciclo 2, confirmada na fonte
   do Smithay 0.7.0 + no log do Ciclo 2 (zero erros de elemento,
   presented=2, tela preta). Correção: hook **pós-commit** em
   `CompositorHandler::new_surface`.
2. **Só o primeiro buffer produzia quadro — faltava o
   `wl_callback.done`.** O foot pedia `wl_surface.frame` e
   travava o loop de render esperando o `done` (um só `attach`
   à superfície principal em todo o `f15-foot1.log`, nenhum
   `commit` depois das teclas). Correção: `present_frames`
   envia o `done` às superfícies do plano após enfileirar (ou
   consumir sem mudança visual — senão um commit sem dano
   trava o cliente para sempre).
3. **Subsurfaces ignoradas.** Não há `SubcompositorHandler`
   separado no Smithay 0.7.0 — o `new_subsurface` é método do
   `CompositorHandler`. Override registrado: subsuperfície
   entra no modelo (`SurfaceRole::Subsurface`, com o `app_id`
   do pai), posição = pai + deslocamento do
   `SubsurfaceCachedState`, presente no plano acima do pai.
4. **Bug real achado ao ligar o hook:** o `update_buffer`
   TOMA o buffer do estado corrente, então o `commit()` passou
   a ver sempre `None` (6 testes quebraram). Correção: snapshot
   da atribuição pendente num hook **pré-commit**
   (`pending_buffers`), consumido no `commit()`; o tamanho do
   buffer agora vem do próprio `WlBuffer` (shm) com fallback
   para o `RendererSurfaceState` (dmabuf). Também implementado
   o `destroyed` (limpa registros de superfícies destruídas).
5. **Instrumentação permanente:** `log::debug!` por commit (id,
   papel, buffer, tamanho, mapeou), `Ok(None)` do elemento
   agora loga a identidade da superfície, log por quadro
   (plano/elementos/dano) e de callbacks enviados.

**Provado no host:** 362 testes aprovados, 0 falhados (359 da
Fase 15 + 3 novos: hook importa o buffer shm, `done` chega ao
cliente e é drenado, subsuperfície mapeia/posiciona/entra no
plano), nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt
limpos. `.deb` reconstruído (release 1.85.1): 7.960.732 bytes,
SHA256 `81b05cbe…628fa` (`polvo-compositor` 12.126.216 bytes);
`dpkg-deb -I/-c` conferidos (sessão do compositor continua
NÃO-padrão).

**CICLO 3 EXECUTADO (autorização do usuário 2026-12-09 22:50 -03):**
VM QEMU 8.2.2, ISO #82, virtio-gpu, TCG (sem `/dev/kvm`), FAT POLVO16
com o `.deb` (SHA256 conferido `81b05cbe…628fa`) + `f16.sh`.
`polvo-desktop 0.1.0-1` instalado (ii), probe com tudo disponível
(drm 1 saída, gbm, egl OpenGL ES 3.2 Mesa 25.0.7 llvmpipe, libseat,
udev 1 GPU, libinput); sessão local sobe/sai limpa; shutdown ACPI
limpo. **FrameStats final: apresentados=12, vblanks=12, falhas=0,
dano_rects=42, vazios=1.** 123 commits, 180 linhas `libinput: tecla`,
12 callbacks enviados, `elemento ausente` = 0.

**Provado na VM (evidência em `docs/evidence/fase16/c3/`):**

- **Janela do foot visível COM TEXTO: PROVADO.** Screendump mostra
  o terminal do foot1 (696×468, fundo #242424) com `$ echo key-ok >
  /mnt/key-test.txt` (2×) e um `$` novo com cursor. Os fixes da ADR
  0030 funcionaram: `elemento ausente` = 0.
- **Tecla executada: PROVADA.** `key-test.txt` contém `key-ok`.
  O `exit` no foot2 foi entregue (10 eventos de tecla, Enter incluído;
  foot2 saiu, plano 18 → 9 superfícies, foco voltou ao foot1).
- **Janela X11 real (Firefox) visível: PROVADA.** Screendump mostra
  o Firefox ESR (1152×720): aba "New Tab", barra de endereço,
  navegação. Commit `id=21 app=Some("firefox-esr") mapeou=true`.
  XWayland :0 rodando.

**NÃO provado no Ciclo 3 — duas causas raiz NOVAS (ADRs 0032/0033):**

- **Clipboard: NÃO provado** (`clip-test.txt` não criado, zero
  `seleção nova`). Causa principal: **o servidor nunca dá flush
  após eventos iniciados por ele** (ADR 0032) — o único
  `flush_clients()` fica na fonte do display e só dispara com
  tráfego do cliente; teclas e callbacks ficam enfileirados até
  outro cliente mandar dados. Causa secundária: o OSC 52 foi
  digitado no prompt e o tty ecoa o ESC como `^[` (ECHOCTL) —
  o teste certo é via `printf '\033]52;c;b2xh\a'`.
- **Foco de teclado em janela X11: LACUNA** (ADR 0033) — quando o
  firefox mapeou, o modelo focou nele mas `focused_window_surface()`
  devolve `None` para janelas X11; o foco foi para "nenhum" e as
  teclas seguintes foram descartadas (`foco=false` — o Enter do
  `foot` nunca chegou, o foot3 nunca nasceu). O clique do ponteiro
  não muda o foco do modelo e ficou enfileirado sem flush.

**Limite honesto da Fase 16 — NÃO provado:** clipboard entre clientes
reais, tecla no firefox (X11), login gráfico na sessão do compositor
(`f16.sh lightdm-compositor` não executado neste ciclo — a Fase 14
já provou parcialmente que o LightDM sobe a sessão; repetir agora,
sem entrada funcional, provaria pouco). O que a VM não provar (GPU
Ironlake real, desempenho real, sessão longa real) fica pendente para
o hardware real do usuário.

**Próximo (Fase 17, proposta):** (1) fix do flush — `flush_clients()`
após eventos do libinput e no timer de 16 ms (ADR 0032); (2) foco de
teclado para janelas X11 (ADR 0033); (3) Ciclo 4 re-provando clipboard
via `printf` + colar, tecla no firefox, login gráfico na sessão do
compositor. Pendente desde a Fase 13, fora do ciclo do compositor:
o shell do foot não sobe sob o Niri na VM.

## Fase 17 — Ciclo 4: flush do servidor + foco X11 (CICLO 4 CONCLUÍDO, 2026-12-10)

Autorizada pelo usuário 2026-12-09 23:26 -03. ADRs 0032/0033
(atualizadas para "implementado") e 0034; harness e evidência em
`docs/evidence/fase17/` (diagnóstico detalhado em `c4/DIAGNOSIS.md`).

**Fixes (com testes no host):**

1. **Flush do servidor (ADR 0032):** `ServerState::flush_clients()`
   (via o `DisplayHandle` guardado) após processar cada lote de
   eventos do libinput e no timer de 16 ms (após `sync_focus()` +
   `present_frames()`). Erro de flush é `log::warn`, não falha do
   loop. Testes novos que NÃO dependem de flush do cliente
   (`TestClient::read_events()` lê sem dar flush):
   `server_flush_delivers_key_without_client_flush` e
   `timer_flush_delivers_server_key_without_client_flush`.
2. **Foco de teclado X11 (ADR 0033):** `register_x11_surface()` —
   registra a `wl_surface` da janela X11 em `surface_ids` (papel
   Toplevel, classe X11 como `app_id`) e em `window_ids`, no mesmo
   lugar onde entram as janelas Wayland; idempotente. Chamado em
   `surface_associated` e em `map_window_request` (ordem
   superfície-antes-do-map). `unmapped_window`/`destroyed_window`
   limpam o `window_ids` da janela fechada. Clique do botão esquerdo
   muda o foco do modelo para a janela sob o cursor (o foco de
   teclado segue no próximo `sync_focus`); movimento do ponteiro
   continua sem mudar o foco. Testes:
   `x11_surface_in_window_ids_gets_keyboard_focus` e
   `pointer_click_focuses_window_under_cursor`.

**Provado no host:** 366 testes aprovados, 0 falhados (362 + 4 novos),
nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt limpos. `.deb`
reconstruído (release 1.85.1): 7.967.030 bytes, SHA256
`bb16799158a9aaf829f92acc9b8ed3c7ce3bc93c5c96dae8bb1ea75773f98e04`
(`polvo-compositor` 12.122.728 bytes); `dpkg-deb -I/-c` conferidos
(sessão do compositor continua NÃO-padrão). Um `cargo test` travou
uma vez por 6+ min sem causa identificada (flake único; as corridas
paralelas depois passaram em segundos — re-checar se repetir).

**CICLO 4 EXECUTADO (autorização do usuário 2026-12-09 22:50 -03):**
VM QEMU 8.2.2, ISO #82, virtio-gpu, TCG, FAT POLVO17 com o `.deb` novo
+ `f17.sh`; dois boots (o segundo só para o login gráfico). Incidentes
do harness: um restart do runtime matou a VM 1 no meio do boot
(QEMU/OVMF/mtools reinstalados do cache local de .debs); o FAT montado
na mão sem `uid/gid/umask` perdeu os primeiros logs (regra: deixar o
`mount_fat()` do script montar); `type.py` não tem `|` no mapa de
teclas (regra do AGENTS.md confirmada — usar redirecionamento).
**FrameStats da sessão local: enfileirados=341, apresentados=341,
vblanks=341, dano_rects=367, vazios=29, falhas=0.**

**Provado na VM (evidência em `docs/evidence/fase17/c4/`):**

- **Tecla imediata no foot1: PROVADA (prova do flush).**
  `key-test.txt` contém `key-ok`, digitado com SÓ o foot1 conectado
  (screendump `c4-02.png`). No Ciclo 3 as primeiras tentativas se
  perdiam até outro cliente conectar.
- **Clipboard via `printf` OSC 52: PROVADO.** `clip-test.txt` contém
  `ola\n` (4 bytes); `seleção nova (Clipboard): 5 mime(s)` às
  03:28:56; o foot2 recebeu a oferta e chamou `receive(...)`, o foot1
  recebeu `send(...)`. **Correção:** `b2xh` é `ola`, não `hi` (a
  expectativa do teste estava errada; o clipboard entregou exatamente
  o que foi codificado). O autotest marcou TIMEOUT por corrida de
  tempo — o arquivo foi criado logo depois da janela de 180 s.
- **Login gráfico na sessão do compositor: PROVADO.** LightDM com
  autologin polvo-compositor (sessão 5, pid 1630); foot lançado dentro
  da sessão (pid 1709); FrameStats apresentados=2, vblanks=2,
  falhas=0; screendump `login-01.png` mostra o foot com prompt. Fecha
  o item parcial da Fase 14.

**Parcial / NÃO provado no Ciclo 4 (ADR 0034):**

- **Tecla no Firefox: PARCIAL.** A janela X11 mapeou e o modelo focou
  nela (`nenhum -> firefox-esr` — o fix da ADR 0033 funciona);
  Ctrl+L abriu o dropdown e as teclas `polvo` foram entregues com
  `foco=true`. Mas o texto NÃO apareceu na barra de endereço
  (`c4-09.png` + crop). Hipóteses sem prova: foco X na popup do
  dropdown dentro do XWayland, ou o novo buffer não apresentado.
- **Troca de foco Wayland ↔ X11: NÃO PROVADA.** `focus-test.txt`
  ausente (TIMEOUT 240 s). Causa 1: ZERO eventos de ponteiro no
  compositor — o mouse emulado do QEMU nunca chega ao libinput do
  guest, então o click-to-focus (testado no host) nunca foi
  exercitado na VM. Causa 2 (bug real, novo): **após o Firefox fechar,
  o foco caiu numa subsuperfície** (`wl_surface@17`, filha do foot1,
  706×5) e as teclas seguintes se perderam (nada executado, `stop`
  não rodou, `foot2alive.txt` ausente). A resolução de foco devolveu
  a última superfície com commit em vez da toplevel da janela focada.
- **Tarefa 5 — polvo-shell sob o Niri: CAUSA RAIZ ENCONTRADA (não é
  bug de código desta fase).** A config embutida na ISO #82 usa `#`
  para comentários (linhas 98–101) em vez de `//`: o Niri falha ao
  parsear o KDL no boot e NENHUM `spawn-at-startup` roda. É o bug da
  Fase 14, corrigido na fonte depois da build #82 — a correção já
  está no `.deb` da Fase 17 e só chega ao sistema na próxima build da
  ISO. Além disso o Niri não tem saídas nesta VM (renderer de
  software ignorado, sem alocador) — limite do ambiente; o shell sobe
  em software, mas o painel é fechado sem saída.

**Limite honesto da Fase 17 — NÃO provado:** tecla no Firefox com
texto visível; click-to-focus no alvo; foco correto após fechar janela
X11 (bug da subsuperfície); digitar na sessão do login gráfico;
sessão longa; desempenho real; GPU Ironlake real. Tudo pendente para o
hardware real do usuário.

## Fase 18 — foco X11, tecla no Firefox, Ciclo 5 (concluída com 1 item pendente)

- **Fix do foco (duas iterações, ADR 0035 + 0036).** (1)
  `focused_window_surface()` só devolve toplevel/popup VIVOS
  (nunca subsuperfície, nunca superfície desmapeada); fallback
  para a próxima janela viva do workspace; popup X11 (OR) entra
  no modelo como Popup (renderiza, sem roubo de foco); eventos
  do XWM logam em `info`. (2) Reparo do foco do modelo quando a
  janela X11 focada morre sem aviso: a re-análise do Ciclo 4
  (ADR 0035) provou que o foco NÃO caiu numa subsuperfície — o
  id de modelo 17 (subsuperfície do foot) e o id de objeto
  Wayland `wl_surface@17` (superfície principal do Firefox) são
  namespaces diferentes; a causa real foi a ausência de
  `unmapped_window`/`destroyed_window` do XWM. O reparo ganhou
  dois portões (ADR 0036): só dispara para janela X11 que JÁ
  apresentou um quadro (`ever_presented`, marcado só no `commit`
  com buffer novo) E está há mais de 180 s sem quadro
  (`REPAIR_GRACE`, desde a última apresentação) — o Ciclo 5c
  provou que o portão sozinho não basta (quadro transitório
  05:52:05, reparo aos 14 s em 05:52:19, primeiro quadro estável
  só 05:54:14). Testes novos que falham sem o fix e passam com
  ele: `x11_focus_before_first_present_keeps_model_focus` e
  `x11_focus_repair_waits_grace_after_last_present`.
- **Ciclo 5 (5a/5b/5c/5d, DIAGNOSIS em
  `docs/evidence/fase18/DIAGNOSIS.md`).** 5a: login cego falhou
  (Ctrl+Alt+F2 não troca de VT com o Niri no VT7) — o ciclo
  passou a usar console serial. 5b: key-test, OSC 52 e clip-test
  (`ola`, por outro nome) provados; o reparo sem portão roubou o
  foco do Firefox antes do primeiro quadro. 5c: o portão levou o
  foco ao Firefox (05:52:05) mas o reparo disparou aos 14 s;
  `destroyed_window` PROVADO (chega no código da Fase 18);
  login gráfico provado. 5d (`.deb` final): key-test, OSC 52,
  clip-test (`ola`, nome certo), focus-test (`focus-ok`) e login
  (`login-ok`) PROVADOS; reparo NUNCA disparou (0×); 219 quadros
  apresentados, 0 falhas; 572 teclas evdev.
- **Tecla no Firefox com texto visível: NÃO PROVADA (pendente
  para a Fase 19).** Novo achado do 5d: o SEAT oscila entre o
  Firefox e o foot1 a cada poucos segundos — quando o buffer do
  Firefox é consumido entre quadros, `focused_window_surface()`
  cai para o foot1 e as teclas digitadas no intervalo vão para
  lá. É o mesmo "morto vs. lento" do reparo, agora no seat: o
  seat precisa ser grudento à janela focada no modelo. Também:
  o screendump/framebuffer está congelado/não confiável sob TCG
  (`c5d-02.png` = `c5d-03.png` byte a byte); verificar texto
  digitado PELO LOG DE TECLAS do foot, nunca só pelo screendump
  (o 5c provou que o screendump inventa repetições que o log
  desmente). O autotest tem uma corrida no clip-test (lê o
  arquivo vazio no instante da criação — esperar conteúdo
  não-vazio).
- **Ponteiro no guest:** o mouse ImExPS/2 existe (event2) e o
  libinput o abre, mas o `mouse_move`/`mouse_button` do HMP não
  gera nenhum evento de ponteiro no compositor (só o aviso de
  lag de 3898 ms) — limite do harness, documentado; a CLI
  `libinput` não está instalada no guest.
- **Números finais:** 371 testes aprovados, 0 falhados, nas
  duas toolchains (stable 1.100.1 e Rust 1.85.1); clippy e fmt
  limpos. `.deb`: 7.971.446 bytes, SHA256
  `44c33453d4bd7ba81fecf23e3ee742a7c3c971a794038f96c465a99986082178`,
  KDL com 0 linhas `#`.
- **ISO: PENDENTE DE UPLOAD.** O `.deb` vendado no repo é da
  Fase 9 (sem compositor, KDL com `#`). Falta subir o `.deb`
  novo para `config/packages.chroot/
  polvo-desktop_0.1.0-1_amd64.deb` no repo `polvolunarck/
  polvo-OS` via navegador (este subagente não tem navegador);
  o push dispara o build para a v0.2-candidate, sem tocar a
  oficial v0.1. O polvo-shell sob o Niri continua pendente de
  ISO nova.

**Limite honesto da Fase 18 — NÃO provado:** tecla no Firefox
com texto visível; click-to-focus; sessão longa; desempenho
real; GPU Ironlake real. Tudo pendente para o hardware real do
usuário.

**Próximo (Fase 19, proposta):** (1) foco do SEAT grudento —
`focused_window_surface()` mantém a última superfície viva da
janela focada no modelo enquanto a janela existe, só caindo
para outra janela quando ela some/morre; (2) re-provar a tecla
no Firefox com texto visível (com o seat grudento + página
renderizada antes de digitar; se o screendump continuar
congelado, provar pela volta via clipboard); (3) corrigir a
corrida do autotest no clip-test; (4) ISO com o `.deb` novo e
re-verificar o polvo-shell sob o Niri.

## Fase 19 — seat grudento, tecla no Firefox, Ciclo 6 (CONCLUÍDA com limite honesto — Ciclo 6 executado)

Autorizada pelo usuário 2026-12-10 06:52 -03. ADR 0037; harness
em `docs/evidence/fase19/` (`f19.sh` com a correção da corrida
do clip-test, `boot-vm.sh`, `type.py`, `key.py`, `hmp.py`,
`serial-daemon.py`, `serial.py`).

**Fix (com teste no host):** seat grudento — novo campo
`ServerState.sticky_focus: Option<(u64, WlSurface)>`, a última
superfície viva que recebeu o foco de teclado para a janela
focada do modelo (gravada no `refresh_keyboard_focus`, depois
do reparo do modelo). O `focused_window_surface()`, antes de
cair para outra janela viva, devolve a superfície grudenta
quando ela pertence à janela focada, a janela é X11, a
superfície ainda existe (`sticky_surface_alive`) e a janela
não está morta (mesmo critério do reparo: apresentou e está sem
quadro há mais que `REPAIR_GRACE` = 180 s). Sem o grude, o
`set_focus` não é chamado no intervalo — sem churn de
enter/leave. **Escopo X11 apenas:** a primeira versão grudava
para qualquer janela e quebrou o teste da Fase 18
(`focus_falls_back_to_live_toplevel_when_focused_window_dies_silently`);
a oscilação observada é do ciclo de vida do buffer do XWayland
e a ADR 0035 fixou o fallback imediato para Wayland (morte
sempre com aviso) — o mecanismo é genérico, o portão é uma
linha (`is_x11_window`).

**Provado no host:** 372 testes aprovados, 0 falhados (371 + 1
novo: `seat_stays_on_x11_window_between_frames` — reproduz o
Ciclo 5d: seat fica na superfície X11 no intervalo sem buffer,
sem enter no foot, tecla chega ao cliente; remapa mantém o
seat; morte de verdade expira o grude e o seat volta ao foot),
nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt limpos. O
teste novo FALHA sem o fix e PASSA com ele (verificado).
`.deb` reconstruído (release 1.85.1): 7.973.176 bytes, SHA256
`89f2f39efc5fc53db90ab0f22a35d84e01d26fc246e925b93c345bfbaa8d695c`
(`polvo-compositor` 12.161.856 bytes, `dpkg-deb -c` conferido);
sessão do compositor continua NÃO-padrão; KDL com 0 linhas `#`.

**Corrida do autotest no clip-test — CORRIGIDA no harness:**
`wait_for_nonempty_file` em `f19.sh` (o `cat >` cria o arquivo
vazio e a colagem preenche depois; o Ciclo 5d registrou `[]`
embora o conteúdo final fosse `ola`).

**ISO nova (build do commit b768427) — STATUS NÃO VERIFICADO
neste assento:** o workflow dispara no push para `main` com
`config/**` (conferido no `polvo-os/.github/workflows/
build-iso.yml`), então o commit das 03:46 -03 deve ter
disparado uma run; mas sem login `gh` e sem navegador neste
assento, o resultado não foi verificável (a busca não indexa a
run; as páginas de commit/release trazidas por texto não
expõem o status de CI). O agente principal precisa conferir
(Actions do repo / release v0.2-candidate) antes de afirmar
que a ISO nova existe. O polvo-shell sob o Niri continua
pendente de ISO nova.

**CICLO 6 — EXECUTADO 2026-12-10 (duas tentativas, 6a/6b; diagnóstico
em `docs/evidence/fase19/c6/DIAGNOSIS.md`).** VM QEMU 8.2.2, ISO #82
(não existe ISO nova — `polvo-os-test18/` ausente), FAT POLVO19 com
o `.deb` (SHA256 conferido no FAT). 6a falhou por erro de harness:
o `run` rodou do console serial (sem `XDG_VTNR`) e o compositor
subiu com 0 saídas DRM — o teclado foi para o getty do tty2
(`key-test` falso). Lição: o `run` TEM que rodar do tty2
(`XDG_VTNR=2` via pam_systemd). 6b (do tty2): **key-test, OSC 52,
clip-test (`ola`, sem a corrida — `wait_for_nonempty_file`
funciona), focus-test (`focus-ok`) e login gráfico PROVADOS;
reparo 0×; 164 quadros apresentados, 0 falhas na sessão local.**
**Seat grudento PROVADO:** 42 s no Firefox sem oscilação apesar de
~10 commits do Firefox (no 5d oscilava a cada poucos segundos);
a única saída (10:25:23) coincidiu com a criação do foot3, não
com intervalo sem buffer. **Tecla no Firefox com texto visível:
PARCIAL, não fechada:** as teclas `polvo` + Ctrl+A/Ctrl+C chegaram
com `foco=true` (evdev 25/24/38/47/24, 10:25:06–08, página branca
renderizada), mas o texto nunca foi confirmado visualmente
(screendump congelado/atrasado) nem pela volta via clipboard — o
foot3 alvo da colagem nunca executou os comandos (duas tentativas;
1ª perdeu as teclas no PS/2 sob carga, 2ª chegou com `foco=true`
mas sem efeito; o foot3 foi lançado sem `WAYLAND_DEBUG=1`, então
não se sabe se recebeu `wl_keyboard.enter` — causa sem prova).
O autotest leu `focus-test: []` (a corrida do clip-test existe
também no focus-test — só o clip-test ganhou
`wait_for_nonempty_file`). **Login gráfico:** 1ª tentativa com 0
quadros/0 teclas por contenção de DRM master com a sessão local;
2ª tentativa (sessão local parada) PROVADA — `login-ok`, 44 quadros,
0 falhas, foot visível no screendump. **Niri:** pendente de ISO nova
(KDL da ISO com 4 linhas `#`, 68–71; KDL do pacote com 0) — e
**achado novo:** o polvo-shell manual rodou contra o compositor da
sessão de login e chegou a `painel 1280x32 + dock` antes de morrer
em `wl_shm#6: error 2: Failed to mmap fd 62` (protocolo fechado
pelo compositor) — primeiro erro concreto do shell numa sessão
gráfica.

**Limite honesto da Fase 19 — NÃO provado:** tecla no Firefox com
texto visível (teclas entregues com `foco=true`, sem confirmação
visual nem via clipboard); click-to-focus; o motivo exato do foot3
não executar os comandos; sessão longa; desempenho real; GPU
Ironlake real. O Firefox continua sendo só aplicativo de teste;
o shell ainda não renderizou numa sessão gráfica (agora com um
erro concreto de `wl_shm` para investigar).

## Fase 20 — wl_shm do polvo-shell, harness, Ciclo 7 (CONCLUÍDA com limite honesto)

Autorizada pelo usuário 2026-12-10 07:45 -03. ADRs 0038 e 0039;
harness em `docs/evidence/fase20/` (`f20.sh` com as 6 correções
do Ciclo 6, `boot-vm.sh`, `serial-daemon.py`, `serial.py`,
`hmp.py`, `key.py`, `type.py`, `OVMF_VARS.fd`).

**Fix wl_shm (causa raiz, com teste no host):** o `present_shm`
do polvo-shell criava o arquivo do pool com `File::create`
(`O_WRONLY`); o Smithay 0.7.0 mapeia o pool com
`mmap(PROT_READ|PROT_WRITE)` — fd `O_WRONLY` falha com EACCES e
o Smithay posta `wl_shm::Error::InvalidFd` ("Failed to mmap fd"),
fechando a conexão. Fix em `crates/polvo-wayland/src/lib.rs`:
`create_pool_file` abre com `O_RDWR` (e o fd vive até depois do
`flush()`). Ver ADR 0038. **Provado no host:** 375 testes
aprovados, 0 falhados (372 + 3 novos, que FALHAM sem o fix e
PASSAM com ele, verificado nos dois sentidos), nas duas
toolchains (1.100.1 e 1.85.1), clippy e fmt limpos. `.deb`
reconstruído (release 1.85.1): 7.974.172 bytes, SHA256
`871a0112bbff72d8e5a9d728b932709afc990902d3d4a51ede98ecff9cee9701`
(`polvo-compositor` 12.161.712 bytes); KDL com 0 linhas `#`.

**Correções do harness (Fase 20):** (a) `run`/`run-root` falham
alto sem `XDG_VTNR`; (b) `wait_for_nonempty_file` também no
focus-test; (c) `lightdm-compositor` para a sessão local antes
do login gráfico; (d) `WAYLAND_DEBUG=1` em todo foot lançado
pelo host; (e) `save-logs <tag>` preserva os logs por tentativa;
(f) `probe` usa `${XDG_VTNR:-}` (não morre no `set -u`).

**CICLO 7 — EXECUTADO 2026-12-10 (diagnóstico em
`docs/evidence/fase20/DIAGNOSIS.md`).** VM QEMU 8.2.2, ISO #82,
FAT POLVO19 com o `.deb` novo (SHA256 conferido no guest).
Primeira tentativa de boot morreu sem rastro (QEMU sumiu 11:09–
11:11, `qemu.log` vazio, sem OOM — causa desconhecida); segunda
tentativa bootou normal. **Provados:** key-test (`key-ok`);
clipboard OSC 52 → colar (`clip-test.txt` = `ola`, foot1 →
foot2); **foco estável no Firefox: 4 min 11 s, 0 oscilações, 0
reparos** (seat grudento); focus-test (`focus-ok`); **login
gráfico** (`login-ok`, LightDM → `polvo-compositor-session`,
43 quadros, 0 falhas — sem a contenção de DRM master do 6b);
**polvo-shell contra o compositor: `painel 1280x32 + dock`,
rc=124 (vivo 20 s), 0 erros `wl_shm`/`mmap`** — o fix está
provado na VM, não só no host. Sessão local: 172 quadros
apresentados, 0 falhas. **Tecla no Firefox com texto visível:
NÃO PROVADA, com a causa isolada:** as teclas chegaram com
`foco=true`, mas a volta via clipboard retornou `ola` e o
screendump ficou congelado (SHA256 idêntico em dois shots com
~8 min de diferença). **Causa raiz: a ponte de seleção
X11↔Wayland não existe** — o `XwmHandler` não implementa
nenhum método de seleção e o padrão do Smithay é
`allow_selection_access() -> false` (ver ADR 0039). Achados:
o foco sai do Firefox quando um toplevel Wayland novo aparece
(11:30:21, na chegada do foot3); foco foot2 → foot1 às 11:26:05
sem janela nova (não investigado); `save-logs` não copiava
`login-key-test.txt` (corrigido no `f20.sh`).

**Limite honesto da Fase 20 — NÃO provado:** tecla no Firefox
com texto visível (exige a ponte de seleção X11↔Wayland, ADR
0039 — próximo passo); pixels do painel/dock do shell
observados diretamente (screendump congelado); o caminho
"foco volta ao foot1 ao fechar a janela X11 focada" (neste
ciclo o foco já tinha saído do Firefox antes do kill);
click-to-focus; sessão longa; desempenho real; GPU Ironlake
real. O Firefox continua sendo só aplicativo de teste.

## Fase 21 — ponte de seleção X11↔Wayland + foco contra toplevels novos (CONCLUÍDA com limite honesto)

Autorizada pelo usuário 2026-12-10 21:43 -03. ADR 0040.

**Ponte de seleção (roteiro da ADR 0039, Smithay 0.7.0):**

- `XwmHandler::allow_selection_access` → `true` só para
  Clipboard (Primary decidido: NÃO ponteado — o compositor não
  anuncia `zwp_primary_selection`).
- `XwmHandler::new_selection` → oferece a seleção X11 aos
  clientes Wayland com `set_data_device_selection` (o `XwmId`
  como `SelectionUserData`); `SelectionHandler::send_selection`
  → pede os bytes ao dono X com `X11Wm::send_selection` (o
  handle do loop vive no `ServerState`, instalado pela
  `LocalSession::new`); sem XWM ou sem handle, EOF honesto.
- `SelectionHandler::new_selection` → encaminha a seleção
  Wayland ao XWayland (`X11Wm::new_selection`, com registo
  `xwayland_forwarded_selection` observável no host);
  `XwmHandler::send_selection` → serve as leituras dos clientes
  X11 a partir da seleção Wayland corrente
  (`request_data_device_client_selection`).
- `XwmHandler::cleared_selection` → limpa a oferta, só se a
  seleção corrente ainda é a vinda do X11 (`x11_selection`) —
  a corrida com o `set_selection` de um cliente Wayland está
  coberta. Sem loop entre os dois sentidos (o XWayland dono no
  X não re-dispara o handler; `set_data_device_selection` não
  chama `new_selection`).

**Foco contra toplevels novos (achado lateral do Ciclo 7, ADR
0039):** DECIDIDO — "janela nova toma o foco" é o comportamento
desejado de um WM normal e o grude (ADR 0037) vale só contra a
oscilação por buffer. Evidência: o Ciclo 7 terminou com o foco
no foot3 e o focus-test passou; todos os ciclos dependem do
fluxo lançar→digitar; estender o grude quebrava-o. O salto
transitório firefox→foot1 (7 s sob TCG, milissegundos no hardware
real) não perdeu teclas. Nenhuma mudança no `sticky_focus` — o
teste novo fixa a decisão (com o grude estendido, ele falha).

**Provado no host:** 382 testes aprovados, 0 falhados (375 + 7
novos, que FALHAM sem a ponte e PASSAM com ela — verificado com
toggle nos dois sentidos, sem git: `cp` de restauro com SHA256
conferido), nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt
limpos. `.deb` reconstruído (release 1.85.1): 7.989.462 bytes,
SHA256 `ebee760c73fcb82b65c1da249475b13057fbf30e1ab0e76df02a1fa6496411fe`
(`polvo-compositor` 12.238.544 bytes); KDL com 0 linhas `#`;
sessão do compositor continua NÃO-padrão.

**Limite honesto da Fase 21 — NÃO provado:** o transporte de
bytes X11→Wayland com XWayland real (`XConvertSelection`) — sem
binário XWayland neste host, só o fio até ao `send_selection`
(oferta + EOF honesto sem XWM) foi provado; a prova de ponta a
ponta é o Ciclo 8 na VM (o roteiro do Ciclo 7 — o
`firefox-text.txt` deve conter `polvo`). Também não provados:
tecla no Firefox com texto visível (depende do Ciclo 8);
click-to-focus; sessão longa; desempenho real; GPU Ironlake real.

**Próximo (Ciclo 8 / Fase 22, proposta):** Ciclo 8 na VM
re-provando a tecla no Firefox via clipboard + key-test,
clipboard, focus-test e login gráfico; investigar o foco foot2 →
foot1 às 11:26:05 do Ciclo 7 (sem janela nova).

## Fase 22 — `polvo` no campo do Firefox + foco foot2→foot1 + KDL da ISO + git log (CONCLUÍDA COM LIMITE HONESTO, 2026-12-11)

Autorizada pelo usuário 2026-12-10 23:44 -03. ADR 0041
(`docs/decisions/0041-foco-foot2-foot1-chegada-x11-fase22.md`).

**Investigação do foco foot2 → foot1 (tarefa 1):** comportamento
esperado, NÃO bug, sem mudança de código. Mecanismo provado com o
log do Ciclo 8 (`docs/evidence/fase21/c8/fat/f21-comp.log`):
a janela X11 mapeia sem buffer → não focável → o refresh de
foco cai no fallback (próxima janela viva por id crescente,
foot1 vence foot2); no 1º quadro o foco aterra no Firefox.
Composição de duas decisões deliberadas ("janela nova toma o
foco", ADR 0040, + fallback para a próxima janela viva, ADR
0035). Teste novo no host
(`x11_window_arrival_focus_passes_through_lowest_id_live_window`,
em `crates/polvo-compositor/src/server.rs`) passa com o código
atual e FALHA com o fallback invertido (verificado com toggle).
**Confirmado ao vivo no Ciclo 9:** 03:45:46 mapa + foco no
foot1; 03:45:48 foco no Firefox; nenhuma tecla no intervalo.

**Harness do Ciclo 9 (`docs/evidence/fase22/`, FAT POLVO22):**
novo estágio `firefox-typed` no autotest (F5 recarregar →
esperar repintura → F6/Tab até o campo → digitar `polvo` +
Ctrl+A/Ctrl+C → sinalizar pelo serial) e novo subcomando
`firefox-status` (últimos 8 commits do Firefox, total de
`buffer=novo`, foco, seleções, processo vivo).

**Provado no host:** 383 testes aprovados, 0 falhados (382 + 1
novo), nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt
limpos. `.deb` reconstruído (release 1.85.1): 7.989.536 bytes,
SHA256 `33f9dc06c3d32de124eca990bae5e10a0eb58a09765694a7bffe32dd2cf77d9c`
(`polvo-compositor` 12.238.912 bytes); KDL com 0 linhas `#`;
sessão do compositor continua NÃO-padrão.

**Provado na VM (Ciclo 9, tentativa c9b; c9a morreu por restart
do runtime ~03:14 UTC):** key-test `key-ok`; clipboard OSC 52
`ola`; **`polvo` no campo do Firefox — `firefox-text.txt` =
`polvo`** (seleção X11 às 03:50:40 após Ctrl+A/Ctrl+C, colado
no foot3); foco estável 7 min 32 s no Firefox; focus-test
`focus-ok` (no foot3 — ver desvio); login gráfico `login-ok`
(sessão do compositor via LightDM, foot pid 5405, 3 quadros,
0 falhas); shell 20 s rc=124, painel 1280x32 + dock, 0 erros
wl_shm; niri-check provado na c9a. FrameStats finais: 361
apresentados / 0 falhas; 177 commits do Firefox.
Ver `docs/evidence/fase22/c9/DIAGNOSIS.md`.

**Desvios e achados (detalhes no DIAGNOSIS):** focus-test no
foot3 em vez do foot1 — o click-to-focus não moveu o foco e o
comp.log não tem nenhum evento de ponteiro (rato PS/2 não
chega ao libinput sob TCG, ou click-to-focus não ligado ao
foco de teclado); não há atalho de troca de foco. GRUB: `down`
chega como Enter (cria linha vazia) — a receita é 125× `right`
+ `end`; a nota do Ciclo 8 ("`down` funciona") estava errada.
O campo do Firefox nunca pintou no screendump (conteúdo
branco apesar dos 177 commits) — o que está provado é o
roundtrip pelo clipboard, não o campo visível.

**KDL da ISO corrigido e PROVADO (tarefas 2 e 5):** o arquivo
`config/includes.chroot/etc/skel/.config/niri/config.kdl` tinha
4 linhas de comentário `#` (68–71, bloco do nm-applet) — KDL não
aceita `#`. Backup em `<workspace>/backups/
polvo-os-kdl-20261211-0245/config.kdl`; correção mínima (só as
4 linhas `#` → `//`, 139 linhas antes e depois). Push via
Contents API, commit `2990559c21f98d87d55e281ad99feda14a628ecd`
(2026-12-11 02:46:38Z), conferido no GitHub: 0 linhas `#`.
**Build #88: run `48700780060`, conclusão `success`** (02:46:44–
02:54:15Z), 13/13 passos success — incluindo "Generate release
notes". Release v0.2-candidate atualizada: ISO **1.470.627.840
bytes, SHA256 `530756133127f98a1174270c8072467bf6cedcf75dde5ad416
82d75cbdfe1e00`** (diferente da #87), em
`<workspace>/polvo-os-test19/` (ISO + SHA256SUMS +
`VERIFICACAO-build88.md`), SHA256 conferido no disco. Oficial
v0.1 intacta. **Sessão niri.desktop PROVADA na VM (ISO #88):**
`niri validate` → `config is valid`, rc=0; sessão via LightDM
com `niri --session` vivo, socket wayland-1 + IPC, e
spawn-at-startup do config do usuário vivo (swaybg, mako,
nm-applet, waybar + waybar-dock). Limite: `niri msg outputs`
vazio e screendump preto — Niri sem saídas sob virtio-gpu/TCG
(ADR 0027). Evidência em `docs/evidence/fase22/kdl/DIAGNOSIS.md`.
Achado lateral: `foot-server.service` falhou na sessão niri
(`status=230/PERSONALITY`) — fora do escopo, registado.

**Causa raiz do `git log` no container — ISOLADA (tarefa 3):**
a hipótese "dubious ownership" da Fase 20 está **falsificada**.
A imagem `debian:trixie` não traz `git` (manifest oficial do
rootfs, 78 pacotes, `grep -i git` vazio), então o
`actions/checkout@v4` cai no fallback de baixar o repo como
tarball via API REST e o workspace fica **sem nenhum `.git`**;
`git log` sem `.git` dá exit 128 — o mesmo código da "dubious
ownership", por isso a Fase 20 confundiu as causas. Reproduzido
localmente (experimentos E1–E3, R1–R3): `safe.directory` resolve
dubious ownership, mas não resolve a ausência de `.git`.
**Fix preparado, NÃO aplicado:** novo passo `Install git for
checkout` antes do Checkout (`apt-get update && apt-get install
-y git ca-certificates` — o `ca-certificates` é obrigatório,
senão o `git fetch` falha no certificado HTTPS), em
`docs/evidence/fase22/build-iso.yml.corrigido2` (YAML validado,
diff mínimo; o `safe.directory` e o fallback ficam como rede de
segurança). Diagnóstico completo em
`docs/evidence/fase22/gitlog-diagnosis.md`. A confirmação ponta
a ponta exige o próximo build (o changelog tem de listar
commits). Não bloqueia nada: o fallback garante a publicação.

**Limite honesto da Fase 22 — NÃO provado:** o campo do
Firefox visualmente com `polvo` dentro; click-to-focus /
ponteiro; sessão longa; desempenho real; GPU Ironlake real.

## Fase 23 — changelog confirmado + click-to-focus + checklist hardware real (CONCLUÍDA COM LIMITE HONESTO, 2026-12-11)

Autorizada pelo usuário 2026-12-11 07:01 -03. ADR 0042
(`docs/decisions/0042-click-to-focus-btn-left-e-log-ponteiro-fase23.md`).

**Changelog no build novo — CONFIRMADO (tarefa 1):** o corpo da
release v0.2-candidate agora LISTA os commits na seção "O que
mudou" (89f268e no topo, depois 2990559, 70e5dcd, b768427…),
sem cair no fallback. A causa raiz do `git log` está fechada
ponta a ponta: instalar o git antes do checkout fez o checkout
clonar o repo com `.git` e o `git log` listar os commits.
SHA256SUMS atual da v0.2-candidate:
`4ead9f15d8edaf89e94e82d6fb24ed3ce2f596669e684db6a5a9c14563d609a9`
(diferente da #88 — ISO nova publicada). Oficial v0.1 intacta.
Nota: o id exato da run do build novo não foi buscado (a
consulta à API de runs falhou no fetch); a publicação com o
changelog completo é a prova de que o build passou e publicou.

**Click-to-focus — causa raiz código + harness (tarefa 2):** a
hipótese "rato PS/2 não chega ao libinput sob TCG" está
falsificada para o movimento (o Ciclo 9 tinha `wl_pointer.motion`
nos clientes). Causas reais: (1) o código focava com botão
evdev 274 (BTN_MIDDLE) comentado como "esquerdo" — o clique
esquerdo real é 272 (BTN_LEFT) e nunca focava; o teste no host
clicava com o mesmo 274 errado e passava. (2) Ponteiro não era
logado — "zero eventos no comp.log" era garantido pelo código.
(3) O harness usava PS/2 relativo; as "coordenadas absolutas"
eram deltas enormes. Correções: constantes BTN_LEFT/RIGHT/MIDDLE
em `input.rs`, clique foca com BTN_LEFT + log do resultado,
log debug de movimento/botão/eixo; teste a clicar 272 FALHA com
o código antigo e passa com o fix; clique do meio não foca.
Diagnóstico em `docs/evidence/fase23/pointer-diagnosis.md`.

**Provado no host:** 383 testes aprovados, 0 falhados, nas duas
toolchains (1.100.1 e 1.85.1), clippy e fmt limpos. `.deb`
reconstruído (release 1.85.1): 8.000.034 bytes, SHA256
`d6686b2e818ef835fe86edae3983537eb584c20db95a904ff8e6015cc7d81169`
(`polvo-compositor` 12.242.720 bytes); sessão do compositor
continua NÃO-padrão.

**Provado na VM (Ciclo 10, tentativa c10c; ISO #88, tablet
absoluto `virtio-tablet-pci`, guest viu "QEMU Virtio Tablet"
event4):** **click-to-focus nos dois sentidos** — clique em
(801,501) focou o foot1 (id 11→1, `click1-test.txt` =
`click1-ok` no shell certo); clique em (150,100) focou o foot2
(id 1→11, `click2-ok`); log com movimento, botão evdev=272 e
mudança de foco. Regressões: key-test `key-ok`; clipboard
`ola`; foco estável sem mudança; login gráfico `login-ok`
(44 quadros, 0 falhas); shell 20 s rc=124, painel 1280x32 +
dock, 0 erros wl_shm. FrameStats sessão local: 103
apresentados / 103 vblanks / 0 falhas. Achados de harness:
`mouse_move` do HMP não entrega ABS ao tablet (posicionamento
absoluto exige QMP); QMP com campo `device` derruba o QEMU
8.2.2, sem o campo funciona. Evidência em
`docs/evidence/fase23/c10/DIAGNOSIS.md`.

**Checklist de hardware real (tarefa 3):** pronto em
`docs/evidence/fase23/checklist-hardware-real.md` — ISO da
v0.2-candidate com SHA256, como gravar no USB e 10 itens de
teste (login Polvo Desktop, shell sob Niri, GNOME otimizada,
loja, Firefox H.264, Android MTP, campo visível, Wi-Fi/áudio/
Bluetooth/USB, sessão longa, persistência/instalador). O teste
é do usuário; nada provado em hardware real.

**Limite honesto da Fase 23 — NÃO provado:** click-to-focus
com rato físico; campo do Firefox visualmente com texto;
oscilação enter/leave em (0,0) do Ciclo 9 não revisitada;
GPU Ironlake real, desempenho real, sessão longa real — só
no hardware real do usuário.

## Fase 24 — ISO e release nomeadas pela fase (CONCLUÍDA, 2026-12-11)

Pedido do usuário 2026-12-11 21:47 -03 (usar o número da
fase em vez da versão no nome da ISO e da release no
GitHub); fase autorizada 21:48 -03. ADR 0043
(`docs/decisions/0043-nomeacao-por-fase-fase24.md`).

**Mecanismo:** arquivo `FASE` na raiz do repo
`polvolunarck/polvo-OS` (só o número), lido pelo workflow
após o Checkout com validação (inválido = build para com
erro, nunca publica nome errado). ISO passa a
`polvo-os-fase<N>.iso` (renomeada antes do checksum, para o
`SHA256SUMS` apontar ao nome final), título da release
"Polvo OS — Fase <N>", artefato `polvo-os-fase<N>`, corpo
sem "0.2" e com o changelog "O que mudou" intacto; `FASE`
nos paths do trigger (mudar a fase dispara rebuild
renomeado). **Tag mantida `v0.2-candidate`, explícito:** é
só o alvo interno rolante; o usuário pediu nome da ISO e da
release, não a tag — trocar a tag criaria release nova por
fase, quebraria links e mexeria na proteção da oficial
v0.1 (intocada). Alternativas descartadas no ADR (input do
dispatch, parse de commit, tag por fase, STATUS de outro
repo).

**Provado nesta fase (host + GitHub):** arquivo `FASE` com
`24` enviado pela Contents API, commit
`a428aff3c328fff9f55acf36305ebfab79289877`, conteúdo
conferido na leitura de volta (`24\n`, blob
`a45fd52c…5474`); workflow atual no GitHub conferido
idêntico ao aplicado na Fase 22 (SHA256 `f1cc1383…1989`) e
com backup em
`<workspace>/backups/polvo-os-workflow-fase24-20261211/`;
workflow corrigido preparado em
`docs/evidence/fase24/build-iso.yml.fase24` (cópia p/ editor
web em `docs/evidence/fase24/upload/build-iso.yml`, SHA256
`8362c468787f3120443c24f725eb216b06ea03efea63ffafc484096106867b08`),
YAML validado com parser (11 passos, "Install git for
checkout" mantido antes do Checkout), lógica de
leitura/validação/renomeação/checksum simulada localmente
(válido → `polvo-os-fase24.iso` + `SHA256SUMS` OK; inválido
→ exit 1). Checklist de hardware real atualizado para a
nomenclatura por fase. **Nenhuma mudança de código no
Polvo Desktop** — sem build/test de Rust nesta fase.

**Prova final fechada (2026-12-11 22:03–22:09 -03):** o
agente principal aplicou o workflow pelo editor web
(commit `0ebfb108bee22cc2e557a3131380b4cab8cee385`,
21:51 -03, só `.github/workflows/build-iso.yml`); o push
disparou o **build #90** (run `48908748745`,
2026-12-12T00:51:02Z → 01:03:11Z, 12m09s, **success**,
todos os passos success, incluindo "Read phase (FASE
file)" e "Rename ISO by phase and generate checksum").
Release publicada: título **"Polvo OS — Fase 24"**,
asset **`polvo-os-fase24.iso`** (1.470.627.840 bytes),
`SHA256SUMS` apontando ao novo nome
(`16a27f663794557909e16c6816f313399e4139533b172b448047150a273dfc44`),
corpo sem "0.2" e "O que mudou" listando commits
(0ebfb10 no topo) — sem regressão das Fases 22/23. ISO
baixada e conferida em `<workspace>/polvo-os-test20/`
(`sha256sum -c` OK; `VERIFICACAO-fase24.md`). **Oficial
v0.1 intacta** (`updated_at` 2026-12-09T11:41:02Z, ISO
1.467.744.256 bytes).

**Limite honesto / resíduo:** o asset antigo
`live-image-amd64.hybrid.iso` (build #89) continua na
pré-release — a publicação sobrescreve assets de mesmo
nome, não apaga os de nome antigo; limpar manualmente ou
no workflow numa próxima fase. Boot desta ISO não provado
nesta verificação (conteúdo = mesmo conjunto do #89, só o
nome mudou); o teste em hardware real do usuário continua
pendente (checklist da Fase 23).

## Fase 25 — atualizar o ambiente na ISO (CONCLUÍDA, 2026-12-14)

Autorizada pelo usuário 2026-12-14 12:18 -03. Parte 1:
preparar o `.deb` atual (código da Fase 23, com sticky
focus, fix `wl_shm` O_RDWR, ponte de seleção e
click-to-focus) para substituir o `.deb` da Fase 18 ainda
vendado na ISO da Fase 24. **Nada foi enviado nesta parte:**
nem o `.deb`, nem o arquivo `FASE` (continua 24 no repo,
pelo que sabemos do estado da Fase 24); nenhum commit/push
no Polvo Desktop; oficial v0.1 intocada; sessão padrão
inalterada.

**Provado no host:** pins mantidos (`calloop =0.14.4`,
`encoding_rs 0.8.35` no `Cargo.lock`, Smithay `=0.7.0`).
Stable 1.100.1: `cargo build --workspace --locked`,
`cargo test --workspace --locked` (**383 aprovados, 0
falhados**), `cargo clippy --workspace --all-targets
--locked -- -D warnings` e `cargo fmt --check` limpos.
Rust 1.85.1: os mesmos quatro comandos com `+1.85.1`,
**383 aprovados, 0 falhados**, clippy e fmt limpos. Logs em
`docs/evidence/fase25/stable-build-test.log` e
`docs/evidence/fase25/rust-1.85.1-build-test.log`.
Observação de harness: dois processos órfãos do binário de
teste do compositor seguraram o pipe do `tee` da corrida
stable depois de todos os testes/clippy/fmt terminarem;
foram encerrados e a corrida fechou com exit 0 — o flake
de órfãos já conhecido, sem falha de teste.

**`.deb` reconstruído:** `cargo +1.85.1 build --release
--workspace --locked` + `sh packaging/build/build-deb.sh`
(log em `docs/evidence/fase25/deb-rebuild.log`). Saída
`packaging/build/polvo-desktop_0.1.0-1_amd64.deb`:
**7.993.030 bytes, SHA256
`9b73b008d7c8409787cca7283bb95011de9af972fa83ed0bc62a9d5a489b0357`**.
Conteúdo conferido com `dpkg-deb -I/-c` e extração
(`docs/evidence/fase25/deb-verification.txt`):
`polvo-shell` (14.437.000 bytes), `polvo-compositor`
(12.242.720), `polvo-settings` (5.469.384), `polvo-runner`
(705.432) e os dois lançadores de sessão executáveis;
`polvo.desktop` (sessão Polvo Desktop sobre Niri, a padrão
da ISO) e `polvo-compositor.desktop` (compositor próprio,
experimental, NÃO-padrão) presentes;
`niri-polvo.kdl` com **0 linhas de comentário `#`**.

**Comparação com o `.deb` da Fase 23:** o container mudou
(8.000.034 → 7.993.030 bytes, −7.004; SHA256
`d6686b2e…1169` → `9b73b008…0357`), mas o payload extraído
é **byte a byte idêntico** — manifestos SHA256 de todos os
arquivos extraídos, incluindo `DEBIAN/control`, iguais
(`docs/evidence/fase25/deb-fase23-manifest.sha256` vs
`deb-fase25-manifest.sha256`). A diferença é só do
container `.deb` (timestamps/compressão do arquivo), não
de código nem de conteúdo empacotado — esperado, porque o
código não mudou desde a Fase 23 (a Fase 24 foi só
nomeação).

**Cópia para o editor web pronta:**
`docs/evidence/fase25/upload/polvo-desktop_0.1.0-1_amd64.deb`,
idêntica por `cmp` ao `.deb` reconstruído (mesmo tamanho e
SHA256 acima), com o mesmo nome do arquivo no repo
(`config/packages.chroot/polvo-desktop_0.1.0-1_amd64.deb`).

**Próximo passo (ordem obrigatória):** (1) o agente
principal sobe a cópia de upload pelo editor web,
substituindo `config/packages.chroot/
polvo-desktop_0.1.0-1_amd64.deb` no repo
`polvolunarck/polvo-OS` e conferindo tamanho/SHA256 do
commit; (2) **só depois** sobe o arquivo `FASE` de 24 para
25 — subir o `FASE` antes dispararia um build com o `.deb`
antigo nomeado fase25; (3) o build publica "Polvo OS —
Fase 25" com `polvo-os-fase25.iso` na pré-release (tag
interna `v0.2-candidate`), sem tocar a oficial v0.1;
(4) verificar build/release/ISO e só então declarar a
Fase 25 concluída. O teste em hardware real do usuário
(checklist da Fase 23) segue pendente e deve usar a ISO
da Fase 25 quando publicada.

**Parte 2 — publicação provada (2026-12-14):** o agente
principal subiu o `.deb` pelo editor web (commit
`101bfc7`); o arquivo `FASE` foi de 24 para 25 via
Contents API (commit `4041ced`, backup em
`<workspace>/backups/polvo-os-fase-20261214/`, leitura de
volta `25\n`). O build intermediário do commit do `.deb`
(run `49321025263`) foi **cancelado** e não republicou
nada nomeado fase24. Build final: run `49321256018`,
head `4041ced`, 2026-12-14T15:24:42Z → 15:32:58Z
(8m16s), **success**. Release **"Polvo OS — Fase 25"**
na pré-release (tag interna `v0.2-candidate`) com
**`polvo-os-fase25.iso`** (1.470.627.840 bytes, SHA256
`307ea927…8043`) + `SHA256SUMS` coerente; "O que mudou"
listando `4041ced` e `101bfc7` no topo. ISO baixada para
`<workspace>/polvo-os-test21/`, `sha256sum -c` OK, e a
prova central: o payload dentro do squashfs é **byte a
byte idêntico** ao manifesto do `.deb` da Fase 25
(`polvo-shell` 14.437.000, `polvo-compositor` 12.242.720,
`polvo-settings` 5.469.384, `polvo-runner` 705.432,
`niri-polvo.kdl` com 0 linhas `#`) — o ambiente atual
está na ISO. Oficial v0.1 intacta (`updated_at`
2026-12-09T11:41:02Z). Resíduo: `polvo-os-fase24.iso`
continua na pré-release ao lado da fase25 (publicação
não apaga asset de nome antigo); não apagado nesta fase.
Verificação completa em
`<workspace>/polvo-os-test21/VERIFICACAO-fase25.md`.
**Não provado:** boot desta ISO e o ambiente em hardware
real — próximo passo é o teste do usuário com a ISO da
Fase 25 (checklist da Fase 23).

## Fase 26 — loja vazia, lentidão, login e troca de sessão (CONCLUÍDA COM LIMITE HONESTO, 2026-12-14)

Autorizada pelo usuário 2026-12-14 13:06 -03, com
acréscimos 13:07–13:09 -03. Primeiro teste em hardware
real (ISO da Fase 25): loja vazia mesmo conectado,
lentidão ao abrir apps, sem interface para trocar de
sessão, logout voltando direto para a mesma sessão.
Pedido: tirar o login automático e usar usuário/senha
próprios definidos por ele (valor não registrado aqui;
só o hash vai no repo/ISO públicos — usuário avisado).
Diagnóstico completo em `docs/evidence/fase26/DIAGNOSIS.md`;
decisões no ADR 0044. **Sem mudança Rust** (configuração
da imagem apenas); `.deb` inalterado.

**Loja — causa raiz provada e reproduzida:** faltava
`ca-certificates` na imagem (só Recommends do
flatpak/libcurl; build usa `--apt-recommends false`).
Sem `/etc/ssl`, o download do catálogo do Flathub
falhava no TLS (curl 77) com o binário da própria ISO;
com o trust store, `flatpak remote-ls flathub` lista
6.041 apps. O remoto `remotes.d` e o plugin estavam
certos; sem plugin PackageKit, o Flathub era a única
fonte — por isso nenhum app. Correção:
`ca-certificates` explícito na lista de pacotes
(commits `5464e77`, `7834483` — o primeiro tinha uma
linha de comentário sem `#` que derrubou os builds
intermediários com exit 123; corrigido no segundo).
Hook inicializa o remoto sem rede; catálogo baixa na
primeira abertura com rede (pode demorar e parecer
vazia por um tempo no hardware lento).

**Login/sessão:** bootappend-live (normal e failsafe)
com `username=polvolunarck user-fullname=polvolunarck
noautologin keyboard-layouts=br keyboard-variants=abnt2`
(`4fdbece`, `8df2b9e`); drop-in do LightDM sem
`autologin-session`, com greeter GTK,
`user-session=polvo` (padrão selecionado; GNOME/Niri/
compositor próprio como opções), `allow-guest=false`,
usuário visível e login manual (`615fc4b`, `2a9b85c`).
Usuário criado no hook de build (UID 1000, home do
skel, grupos do live + sudo, AccountsService
`Session=polvo`; `976abaf`). Caminho visível de sair:
botão Sair na Waybar do skel (`ed0b9e2`), entrada
"Sair / trocar sessão" no menu de apps (`50ece48`) +
script que encerra a sessão logind (`55620d2`), além do
Config → Sair que o shell já tinha.

**Desempenho ao abrir apps (só configuração):** hook
mascara globalmente `waybar`/`mako`/`localsearch-3` de
usuário (duplicação real nas sessões Niri/GNOME; na
Polvo o graphical-session.target provavelmente nem
ativa) e gera caches de fontes/ícones que faltavam;
drop-ins `ConditionKernelCommandLine=!boot=live` para
apt-daily/apt-daily-upgrade/NetworkManager-wait-online
(`a0859a6`, `aaab871`, `108f494` — este último é
cosmético de boot, registrado como tal);
`foot-server.service` condicionado à sessão Niri
(`fcf37dd`). Zram já existia e estava certo. O piso de
lentidão (squashfs xz frio em USB + pouca RAM + apps
grandes) nenhuma correção de serviço elimina.

**Publicação:** `FASE` 25 → 26 (`807ab24`, backup em
`<workspace>/backups/polvo-os-fase-20261214/`). Build
run `49339932307` (head `7834483`) **success** em
9m47s; release **"Polvo OS — Fase 26"** na pré-release
(tag interna `v0.2-candidate`) com
`polvo-os-fase26.iso` (1.472.069.632 bytes naquela
build, SHA256 `69ee4d28…6a0b`) e changelog listando os
commits da fase. Commits seguintes (`8df2b9e`,
`2a9b85c`, `fcf37dd`) republicaram a mesma release —
conferido na página da release (changelog com
`fcf37dd` no topo). Oficial v0.1 intacta. Resíduos:
`polvo-os-fase24.iso` e `polvo-os-fase25.iso` continuam
na pré-release (a fase25 foi sobrescrita por um build
intermediário só com o `auto/config` novo); não
apagados nesta fase.

**Fechamento (aprovação do usuário 2026-12-14 14:54
-03):** os dois arquivos pendentes foram enviados
arquivo a arquivo via Contents API, com leitura de
volta idêntica ao preparado — hook com limpeza do
seletor (`babc747`, 17:57:38Z; diff só as 5 linhas que
removem `gnome-wayland.desktop` duplicado e
`lightdm-xsession.desktop` quebrado; backup do
anterior em `<workspace>/backups/
polvo-os-fase26-fechamento-20261214/`) e drop-in do
`foot-server.socket` (`4dbd5a3`, 17:58:00Z). Build
run `49354264847` (#109, head `4dbd5a3`) **success**
em 7m56s (a run do commit anterior foi cancelada por
substituída); release "Polvo OS — Fase 26"
republicada com `4dbd5a3`/`babc747` no topo do
changelog. ISO final `polvo-os-fase26.iso`
1.472.069.632 bytes, SHA256 `75a3c11a…3ae`, baixada
para `<workspace>/polvo-os-test22/` com
`sha256sum -c` OK e squashfs conferido (ca-certificates
+ trust store com 148 certificados, sem autologin,
greeter com `user-session=polvo`, usuário
`polvolunarck` UID 1000 com home do skel e grupos
sudo/audio/video/plugdev/netdev, AccountsService
`Session=polvo`, botão/entrada Sair, seletor só com
gnome/niri/polvo/polvo-compositor, foot-server
service+socket só no Niri, máscaras
waybar/mako/localsearch, caches de ícones,
bootappend com `noautologin` + ABNT2). Registro em
`<workspace>/polvo-os-test22/VERIFICACAO-fase26.md`.
Oficial v0.1 intacta; resíduos fase24/25 na
pré-release, não apagados.

**Não provado:** loja listando/instalando, greeter/
login/troca de sessão e desempenho real — só o reteste
do usuário no hardware fecha, idealmente com
persistência limpa (overlay antigo pode esconder
usuário/home novos e manter autologin). Checklist
atualizado em
`docs/evidence/fase23/checklist-hardware-real.md`.

## Fase 27 — kernel panic da Fase 26, boot limpo e greeter (CONCLUÍDA COM LIMITE HONESTO, 2026-12-14)

Autorizada pelo usuário 2026-12-14 15:45 -03: "Pode
começar a Fase 27". Reteste da Fase 26 no hardware real
deu kernel panic no boot (~16,5 s, init saiu com 127).
Diagnóstico completo em `docs/evidence/fase27/DIAGNOSIS.md`;
decisão no ADR 0045. **Sem mudança Rust.**

**Panic não reproduzido:** ISO íntegra da Fase 26 bootou
na VM limpa (kernel/initrd direto, entrou no systemd) e
com persistência antiga simulada (overlay montado e
escrito, live-config terminou, LightDM iniciou,
`graphical.target` alcançado), sem panic nos dois casos.
UEFI abriu o GRUB; BIOS chegou ao login tty1. Kernel da
Fase 26 é byte a byte igual ao da Fase 25; conteúdo do
initrd é igual ignorando mtimes; únicos pacotes novos
foram `ca-certificates` e `openssl`. Sem evidência de
regressão da imagem: gravação do pendrive, persistência
real corrompida/incompatível ou condição de
firmware/hardware continuam possíveis e só o reteste
limpo no hardware fecha. Causa exata não declarada.

**Correção de robustez:** entrada padrão não usa mais
`persistence`, para overlay antigo não sequestrar ISO
nova. Menu GRUB próprio
(`config/bootloaders/grub-pc/grub.cfg`, `dc16f6e`) com
"iniciar limpo (recomendado)" padrão, "iniciar com
persistencia" explícita, modo seguro, instalador
preservado e "Verificar integridade do pendrive" sem
persistência; `auto/config` sem `persistence` no
bootappend-live (`dd092e6`); `FASE` 26 → 27 (`07e15fc`).
Backup em `<workspace>/backups/polvo-os-fase27-20261214/`;
envio arquivo a arquivo via Contents API com leitura de
volta idêntica.

**Achado da prova de boot:** a primeira ISO da Fase 27
chegou ao tty1 sem greeter em BIOS e UEFI. Console
serial provou `lightdm.service` falhando com exit-code
1: a imagem não tinha `xserver-xorg-core`, e o greeter
GTK roda em Xorg. O autologin antigo escondia isso
lançando a sessão Wayland direto; sem autologin, o
greeter é obrigatório. Correção antes do fechamento:
`xserver-xorg-core`, `xserver-xorg-input-libinput` e
`xserver-xorg-video-fbdev` explícitos na lista de
pacotes (`95709ac`, leitura de volta idêntica).

**Publicação e prova:** release **"Polvo OS — Fase 27"**
na pré-release (tag interna `v0.2-candidate`), changelog
com `95709ac`/`07e15fc`/`dd092e6`/`dc16f6e` no topo.
ISO final `polvo-os-fase27.iso` **1.474.953.216 bytes**,
SHA256 `2b83ed78…8cd`, baixada para
`<workspace>/polvo-os-test23/` com `sha256sum -c` OK;
squashfs conferido (menu limpo/persistência explícita,
ca-certificates, Xorg + libinput + fbdev, usuário
`polvolunarck`, LightDM sem autologin com
`user-session=polvo`, seletor limpo). Registro em
`<workspace>/polvo-os-test23/VERIFICACAO-fase27.md`.
Boot da ISO final na VM (UEFI/OVMF, virtio-gpu, TCG):
menu capturado, entrada limpa sem panic e **greeter
capturado** com usuário `polvolunarck` e campo de senha
(`docs/evidence/fase27/menu-fase27.png`,
`greeter-fase27.png`). Oficial v0.1 intacta; resíduos
fase24/25/26 na pré-release, não apagados.

**Não provado:** boot/login/sessão/loja/desempenho no
hardware real e login na VM (senha não registrada nem
usada pelo coordenador). Reteste do usuário: gravar a
Fase 27 limpa, bootar pela entrada padrão limpa, entrar
como `polvolunarck`, abrir a loja conectado, sair e
trocar de sessão pelo greeter.

## Fase 28 — compositor: sessão nua sem tela preta (parte compositor CONCLUÍDA COM LIMITE HONESTO, 2026-12-14)

Autorizada pelo usuário 2026-12-14 18:11 -03, após o relato no
hardware real: sessão do compositor próprio abre com tela preta,
nada mexe, nem o cursor aparece. ADR 0046. Causa por construção:
o lançador só fazia exec do compositor, nenhum cliente era
lançado, o shell embutido não desenha, `WAYLAND_DISPLAY` nunca
era exportado, sem dano inicial, fundo preto, nenhum cursor,
sem atalho de saída — na VM o harness sempre lançava o `foot`
de fora, então a sessão nua nunca tinha sido provada.

**Implementado:**

1. `WAYLAND_DISPLAY` exportado com o nome real do socket no
   processo da sessão e no ambiente dos filhos.
2. Dano total forçado na criação de cada saída ativa + fundo do
   tema `#0a1929` (não preto) no `present_frame`: modeset OK sem
   cliente mostra fundo + cursor no primeiro tick.
3. Autostart (`autostart.rs`): `polvo-shell` (cliente
   layer-shell, ao lado do binário ou no `PATH`) + `foot`
   (`PATH`), após o socket e a checagem de saída; sucesso/falha
   logados por filho; filho morto é recolhido no tick e logado,
   sem relançar e sem derrubar o compositor; filhos mortos no
   fim da sessão. `POLVO_COMPOSITOR_NO_AUTOSTART=1` desliga
   (harness). Não roda no `LocalSession::new` (testes/host).
4. Conector certo + log: sonda só lista conectados no modelo
   (havendo algum); escolha prefere conectado+nome da saída >
   conectado > nome > qualquer elegível, com aviso explícito sem
   conectado; encoder sem CRTC ligado usa o primeiro CRTC
   possível; candidatos e escolha (conector/estado/modo/CRTC)
   e versão EGL/suporte a dano vão para o log.
5. Sem nenhuma saída ativa no caminho real da sessão local:
   erro alto e encerramento (volta ao greeter) em vez de tela
   preta eterna. Escape de dev:
   `POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1`. Probe/testes intactos.
6. Cursor software mínimo: dois retângulos sólidos (contorno
   escuro + miolo claro, 12×18) na posição do ponteiro, na
   frente de tudo, dano ao mover. Não é `set_cursor` do cliente
   nem plano de hardware — pendente com motivo na ADR 0046.
7. Ordem dos elementos corrigida para frente→fundo (o Smithay
   exige; o plano fundo→topo punha o painel atrás de toplevel
   em tela cheia).
8. Sair pelo teclado: Super+Q ou Ctrl+Alt+Backspace (não vai
   para o cliente). Troca de VT Ctrl+Alt+F1..F12 **pendente**:
   exige `switch_session` e a sessão libseat é movida para o
   libinput (ADR 0046).

**Provado no host:** 393 testes aprovados, 0 falhados (383 + 10
novos: autostart 5, escolha de conector 3, atalho de saída 1,
cursor 1), nas duas toolchains (stable 1.100.1 e Rust 1.85.1);
clippy `--all-targets -D warnings` e `fmt --check` limpos nas
duas. Binário no host sem GPU: `--local-session` exporta
`WAYLAND_DISPLAY=wayland-1`, loga 0 ativo(s) de 0 e sai 1 com o
erro claro; com `POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1` o autostart
lançou o `polvo-shell`, que conectou e logou `painel 1920x32 +
dock`, o `foot` ausente neste host foi logado sem derrubar a
sessão, e SIGTERM encerrou limpo. (Um `cargo test` da 1.85.1
ficou preso no pipe por dois processos órfãos do binário de
teste — mortos na mão; os 393 passaram. Mesmo padrão do flake
registrado na Fase 17.)

`.deb` reconstruído (release 1.85.1): 8.009.330 bytes, SHA256
`5ce7b0e49dcb31191c58fecf0b04d25da0f6f1f8e4b6e0aae77bfab95675541c`
(`polvo-compositor` 12.328.656 bytes); `dpkg-deb -I/-c`
conferidos; cópia idêntica (`cmp` OK) em
`docs/evidence/fase28/upload/polvo-desktop_0.1.0-1_amd64.deb`.
NÃO subido — aguarda o coordenador.

**Limite honesto da Fase 28 (compositor) — NÃO provado:** quadro
real no Ironlake; painel/dock/foot visíveis na sessão nua;
cursor seguindo o mouse real; atalho de saída no hardware.
Prova na VM da sessão nua: instalar o `.deb`, entrar pela sessão
do compositor no LightDM (ou `--local-session` do tty) **sem o
harness lançar cliente nenhum** e sem
`POLVO_COMPOSITOR_NO_AUTOSTART` — esperar fundo `#0a1929` +
cursor + painel/dock + foot, `autostart:` no log e quadros
apresentados > 0 no arquivo de estado; Super+Q volta ao greeter.

### Fase 28 — driver AIC8800DC + GNOME + git na ISO (parte publicada, 2026-12-14)

Pedidos do usuário 2026-12-14 18:04 -03 (driver já instalado na
ISO, GNOME com minimizar/maximizar, sem travamento ao trocar de
janela, otimizar ao máximo, git já instalado). Investigações em
`docs/evidence/fase28/driver/RELATORIO.md` e
`docs/evidence/fase28/gnome/RELATORIO.md`. Enviado arquivo a
arquivo via Contents API com leitura de volta idêntica (backup do
remoto anterior em `<workspace>/backups/polvo-os-fase28-20261214/`):
doc/verify/pin/manifesto do driver (`ef93da8`, `38519b5`,
`0b08c42`, `b0ef00a`), softdep + `polvo-wifi-diagnose` (`7be8dfc`,
`43b3580`), override GNOME + loja sem autostart + skel GTK sem
animação (`1b40d72`, `9072f7d`, `2a8f4c3`, `008fc75`),
`git`+`openssh-client` na lista de pacotes (`ff54526`), hook
`0110` GNOME (`828ec7f`: compila schemas, mascara 6 plugins
inertes do gnome-settings-daemon, prova git/ssh) e hook `0200`
AIC8800 (`8d31192` + fix `0261c61`): compila
`shenmintao/aic8800d80` main pinado `12ee4113` (tarball sha256
conferido) contra os headers exatos `6.12.117+deb13-amd64`,
instala `aic8800_fdrv`/`aic_load_fw`, só o firmware `aic8800DC`
(22), `aic.rules`, depmod/modprobe --dry-run/vermagic conferidos
no hook, e purga a toolchain **sem purgar `ca-certificates` nem
`kmod`** (sem regressão da Fase 26). O +x do
`polvo-wifi-diagnose` é garantido pelo próprio hook (a Contents
API não preserva o bit; os hooks o live-build executa, como o
0100 já provava).

**Build e prova:** build #124 (run `49395982951`) success —
primeira compilação provada do driver; a conferência achou
resíduo `make`/`binutils`/`patch` e `.ko` sem strip (28 MB),
corrigido em `0261c61` (purge explícito + strip de debug).
Build #125 (run `49400151346`, head `0261c61`) **success**.
ISO candidata ainda nomeada `polvo-os-fase27.iso` na pré-release
`v0.2-candidate`: 1.495.203.840 bytes, SHA256 `f6c2e59e…f2c`,
baixada para `<workspace>/polvo-os-test24-candidato/` com
`sha256sum -c` OK e squashfs conferido item a item (módulos com
vermagic `6.12.117+deb13-amd64`, aliases `a69c:88dc/88de` e
`3625:0110`, firmware 22, `aic.rules`, softdep, sem
gcc/dkms/make/ld/headers, `ca-certificates` presente, git/ssh
presentes, button-layout `appmenu:minimize,maximize,close` e
demais defaults via `gsettings` no `gschemas.compiled` da
imagem, máscaras dos 6 plugins, loja `Hidden=true`). Registro em
`<workspace>/polvo-os-test24-candidato/VERIFICACAO-candidato-fase28-parcial.md`.
Boot UEFI na VM: menu, entrada limpa sem panic, systemd até
`multi-user.target` com LightDM iniciando (greeter não capturado
nesta corrida). Oficial v0.1 intacta.

**Estado:** `FASE` continua **27** de propósito — esta parte está
publicada na árvore e na ISO candidata, mas a Fase 28 só fecha
quando o `.deb` novo do compositor (acima) for subido e então
`FASE` 27 → 28. Pendência: o corpo da release ainda diz "Wi-Fi
AIC8800DC NÃO incluído" (linha fixa do workflow, que a Contents
API não edita por falta de escopo `workflow`; corrigir pelo
editor web). **Não provado:** Wi-Fi real com o adaptador
(inclusive `chip_mcu_id` main vs legacy-mcu1 e Secure Boot),
GNOME no hardware real (botões, troca de janela clicando, loja),
greeter/login desta candidata na VM.

### Fase 28 — release oficial + horário em staging (ordens 2026-12-14 19:28–19:30 -03)

Ordens do usuário: (a) configurar horário + horário automático;
(b) **só compila quando ele mandar** — nenhum push que dispare
build sem o comando dele; (c) "pode fazer uma release nova, o
sistema já esta feito, não precisa ficar botando em rascunho" e
"de agora em diante faço como release oficial" — releases deixam
de ser pré-release/rascunho e passam a oficiais.

**Estado conferido no GitHub (API pública, 2026-12-14):** build
final da Fase 28 já tinha disparado antes da ordem (b) chegar
(run `49407096173` success) e publicou "Polvo OS — Fase 28" como
**pré-release** na tag `v0.2-candidate` (ISO
`polvo-os-fase28.iso` 1.495.203.840 bytes + `SHA256SUMS`; assets
antigos fase24–27 ainda na mesma release). Oficial antiga
"Polvo OS 0.1" (`v0.1-candidate`, não pré-release) continua
**Latest** e intacta. **Nada foi compilado** depois das ordens.

**Promoção a oficial:** o conector GitHub (MCP) só tem leitura de
releases (`list_releases`, `get_release_by_tag`,
`get_latest_release`) — não há ferramenta de editar release, logo
tirar o selo de pré-release e marcar Latest exige o navegador
(agente principal) ou o próprio usuário: abrir a release
"Polvo OS — Fase 28", Edit, desmarcar "Set as a pre-release",
marcar "Set as the latest release", salvar. Título, ISO,
SHA256SUMS e changelog não mudam; nenhum build é disparado.

**Workflow oficial preparado, NÃO enviado** (upload de workflow
dispara build, proibido sem ordem): 
`docs/evidence/fase28/upload-workflow-oficial/build-iso.yml`
(YAML validado, SHA256 `db90a910…084e`). Mudanças vs. o aplicado
(`fc02ca8`): `prerelease: false`, `make_latest: true`, tag por
fase `fase-<N>` (cada fase publica a sua release oficial; nenhum
build sobrescreve release oficial de fase anterior; recompilar a
mesma fase atualiza só a dela), corpo sem o aviso de "build
candidata". As tags `v0.1-candidate` e `v0.2-candidate` ficam
intactas. Atenção ao compilar o horário: com `FASE` ainda 28, o
build criaria a release oficial na tag `fase-28`, distinta da
Fase 28 promovida em `v0.2-candidate` — decidir então se sobe o
`FASE` para 29 ou aceita a tag nova como a oficial da fase.

**Horário em staging, aguardando comando de compilar:**
`docs/evidence/fase28/horario/` (RELATORIO.md + staging/):
`systemd-timesyncd` na lista de pacotes + hook `0120` (fuso
America/Sao_Paulo, `/etc/timezone`, NTP habilitado). Estado
provado na ISO: fuso UTC e sem NTP hoje. Aplicar tudo (horário +
workflow oficial) numa sequência só quando ele mandar compilar.

**Reteste Wi-Fi 2026-12-14 20:00–20:09 -03 + Fase 29 em
andamento:** adaptador plugado não apareceu nada; foto do dmesg
provou a causa — o adaptador é `a69c:8d80` (chip AIC8800D80, não
o DC `88dc`), `aic_load_fw` carregou mas pediu
`/lib/firmware/aic8800D80/fw_patch_table_8800d80_u02.bin` e deu
-2 (ENOENT): a Fase 28 embarcou só `aic8800DC/`. Correção
preparada em `docs/evidence/fase28/wifi-firmware/` (hook instala
D80 18 arquivos + DC 22; ~0,6 MB a mais na ISO comprimida;
`polvo-wifi-diagnose` movido de sbin para `/usr/local/bin`, fora
do PATH era "command not found"). Às 20:10 -03 ele reforçou
autonomia total ("não precisa pedir permissão") e caiu a espera
por comando de compilar: firmware + horário enviados via
Contents API (commits `ca79bda`, `e5a9503`, backup em
`<workspace>/backups/polvo-os-fase29-20261214/`, leitura de volta
idêntica). Parado exatamente antes do `FASE`: falta o agente
principal subir o workflow oficial pelo editor web
(`upload-workflow-oficial/build-iso.yml`, SHA256 `db90a910…084e`)
e só então `FASE` 28→29 publica a oficial "Polvo OS — Fase 29"
na tag `fase-29`, com a Fase 28 oficial intacta. Roteiro único em
`docs/evidence/fase28/ROTEIRO-COMPILAR.md`. Wi-Fi real só o
reteste dele fecha.

### Fases 29 e 30 — CONCLUÍDAS (2026-12-14, reteste no hardware pendente)

Workflow oficial subido pelo agente principal (commit `c7120a4`).
`FASE` 28→29 commit `9015a16`; build final run `49417141217`
success (intermediários cancelados, Fase 28 não republicada).
Release **oficial** "Polvo OS — Fase 29" (tag `fase-29`,
prerelease=False), ISO 1.496.678.400 bytes SHA256 `bc4703df…b267`
conferida em `<workspace>/polvo-os-test25/` (sha256sum OK,
squashfs: firmware D80 18 + DC 22, .ko vermagic 6.12.117,
timezone/timesyncd, diagnose em /usr/local/bin, git, GNOME
botões, greeter sem autologin, polvolunarck). Boot VM UEFI até o
greeter sem panic — mas o relógio do greeter estava em UTC:
live-config `0070-tzdata` sobrescreve /etc/timezone para Etc/UTC
sem `timezone=` no boot. **Fase 30** corrigiu num envio só
(commit `18bf321`: `timezone=America/Sao_Paulo` no bootappend +
FASE 30): build run `49422612899` success, release **oficial**
"Polvo OS — Fase 30" (tag `fase-30`, Latest), ISO SHA256
`a963aef2…38e` em `<workspace>/polvo-os-test26/`, boot VM até o
greeter com relógio em America/Sao_Paulo provado. Fase 28
oficial e 0.1 intactas. Evidência em
`docs/evidence/fase29/VERIFICACAO-fase29-30.md`. Não provado:
Wi-Fi real, NTP com rede real, GNOME no hardware.

### Fases 31 e 32 — GNOME padrão; erro da 31 corrigido na 32 (2026-12-16, reteste no hardware pendente)

Fase 31 (commit `e9e701e`, release oficial tag `fase-31`): GNOME
padrão (`user-session=gnome`, AccountsService `Session=gnome`),
grupos render/input e Shell forçado a software com
`LIBGL_ALWAYS_SOFTWARE=1`. **Isso quebrou o GNOME até na VM** —
journal da prova: "Not allowed to force software rendering when
API explicitly selects a hardware device" + segfault do
gnome-shell em libgallium, sessão caindo no OnFailure e autologin
ciclando greeter↔preto. `LIBGL_ALWAYS_SOFTWARE` é o mecanismo
errado para Mutter Wayland/GBM; a Fase 31 não deve ser usada.

Fase 32 corrigiu testando variantes na VM sobre a ISO da 31 antes
de publicar (`docs/evidence/fase32/variantes/VARIANTES.md`): V1
`MESA_LOADER_DRIVER_OVERRIDE=llvmpipe` abriu (0 failed, sem
fallback kms_swrast no journal; probe EGL/GBM com
`GL_RENDERER=llvmpipe` e override=crocus provando que o loader
honra o override no device GBM — no Ironlake troca o crocus pelo
llvmpipe); V2 `GALLIUM_DRIVER=llvmpipe` abriu só pelo fallback
padrão, sem provar forçar, rejeitada. Publicada num envio só
(commit `868427e`: drop-in + hook 0130 conferindo o novo env e
proibindo `Environment=LIBGL...` + `FASE` 32; backup em
`<workspace>/backups/polvo-os-fase32-20261216/`), build run
`49955211433` success, release **oficial** "Polvo OS — Fase 32"
(tag `fase-32`, Latest), ISO SHA256 `c4994bac…34c47` em
`<workspace>/polvo-os-test28/` (sha256sum OK, squashfs conferido:
drop-in final, GNOME padrão, sessões gnome/niri/polvo/
polvo-compositor, firmware D80 18 + DC 22, timezone). Prova VM:
greeter limpo com relógio -03 e sessão GNOME abrindo desktop
(terminal com min/max, journal sem segfault/fallback, 0 failed) —
`docs/evidence/fase32/prova/PROVA.md`. Fases 28/30/31 intactas.
**Não provado:** GNOME no Ironlake real (causa exata do loop da
Fase 30 segue sem journal do hardware), Wi-Fi, horário com rede,
troca de sessão no hardware.

### Fase 33 — Wi-Fi gráfico sem terminal (2026-12-17, reteste no hardware pendente)

Diagnóstico dele no hardware (foto do `polvo-wifi-diagnose`,
2026-12-17 01:40 -03): adaptador 368b:8d81 reconhecido, módulos
carregados, firmware presente, interface criada, NetworkManager
vendo wifi disconnected — driver OK, faltava ícone/opção na tela.
Causa provada (`docs/evidence/fase33/audit/AUDIT.md`,
`vm-diag/DIAG.md`): nm-applet dependia de StatusNotifierWatcher/
host de bandeja que Niri/Waybar e o polvo-shell não têm; clique no
módulo `network` abria o editor de perfis, não o seletor de redes.
Correção: botão `custom/wifi` sempre visível na Waybar abrindo
`gnome-control-center wifi` (clique direito: nm-connection-editor),
`/usr/local/bin/polvo-wifi-status`, app `polvo-wifi.desktop` +
favorito no dock da sessão Polvo, duplicidade do nm-applet no Niri
removida, hook 0140 conferindo tudo no build. Publicada com
autorização dele (07:41 -03; tentativa anterior expirou na
aprovação) num envio só de 8 arquivos (commit `e74b9cc`, HEAD
anterior `868427e` conferido), build run `50034151236` success,
release **oficial** "Polvo OS — Fase 33" (tag `fase-33`, Latest,
prerelease=False), ISO SHA256 `19dc642b…1580` em
`<workspace>/polvo-os-test29/` (sha256sum OK, squashfs conferido).
Prova VM: greeter limpo com relógio -03 e GNOME abrindo com
indicador de rede (`docs/evidence/fase33/prova/PROVA.md`).
**Não provado:** botão Wi-Fi visual e conexão real (VM sem Wi-Fi;
Niri não renderiza na virtio-gpu sem virgl), GNOME no Ironlake —
reteste dele pendente.

### Fase 34 — teclado brasileiro ABNT2 em tudo (2026-12-17, reteste pendente)

Pedido dele: "teclado brasileiro" (22:37 -03). Auditoria na imagem
da Fase 33 (`docs/evidence/fase34/audit/AUDIT.md`): `/etc/default/keyboard`
era `us`, override GNOME sem `input-sources` (GNOME caía no `us`),
compositor próprio `XkbConfig::default()` US; Niri/Polvo já
br/abnt2, greeter/console só pelo bootappend. Correção num envio
só de 4 arquivos (commit `3d75274`): override GNOME
`sources=[('xkb', 'br+abnt2')]`, `/etc/default/keyboard` br/abnt2,
hook 0150 conferindo tudo no build e patchando o lançador do
compositor com `XKB_DEFAULT_LAYOUT=br XKB_DEFAULT_VARIANT=abnt2`,
FASE 34. Build run `50203672036` success, release **oficial**
"Polvo OS — Fase 34" (tag `fase-34`), ISO SHA256 `10e2e92b…82fc`
em `<workspace>/polvo-os-test30/` (sha256sum OK, squashfs
conferido), boot VM greeter em 255s com relógio -03 sem panic
(`docs/evidence/fase34/prova/PROVA.md`). **Não provado:** ç/acentos
no hardware real e no sistema instalado; persistência antiga com
dconf do usuário pode vencer o default novo no GNOME.

## Concluído

- [x] Fase 0: auditoria real (SO, kernel, CPU, RAM, disco, Rust,
      Wayland, EGL, Niri, rede) — valores em `initial-audit.md`.
- [x] Licença MIT escolhida e registrada (ADR 0001).
- [x] Workspace Cargo (edition 2021, MSRV 1.75) + `rust-toolchain.toml`.
- [x] Rust instalado via rustup stable, por usuário, com autorização
      do usuário (2026-12-08 17:43 -03): rustc 1.100.1, cargo 1.100.1,
      rustup 1.29.3. Nenhum pacote apt instalado então. crates.io
      acessível.
- [x] Dev libs instaladas via apt, com autorização do usuário
      (2026-12-08 17:49 -03): libwayland-dev 1.22.0, libegl-dev 1.7.0,
      libgles-dev 1.7.0, libdrm-dev 2.4.125, libinput-dev 1.25.0,
      libseat-dev 0.8.0, wayland-protocols 1.45, libxkbcommon-dev
      1.6.0, pkg-config 1.8.1, libpipewire-0.3-dev 1.0.5,
      libnm-dev 1.46.0. Nada além dessa lista.
- [x] Fase 2 — dependências escolhidas e registradas (ADR 0005):
      wayland-client 0.31.15, wayland-protocols 0.32.9 (fixado com
      `=` : 0.32.13 exige Rust 1.86 > 1.85.1 do Debian 13),
      wayland-protocols-wlr 0.3.9, wayland-backend 0.3.17; sem
      smithay-client-toolkit nesta fase (justificativa no ADR).
      MSRV do workspace continua 1.75.
- [x] Fase 2 — `polvo-wayland`: `Client::connect()` real
      (`Connection::connect_to_env` + 2 roundtrips), enumeração de
      globais (`GlobalInfo`/`GlobalKind`), bind de wl_compositor /
      wl_shm / wl_output / wl_seat / zwlr_layer_shell_v1, detecção
      de saídas (`OutputInfo`: nome, make/model, modo corrente,
      escala, refresh; fallback do `Done` para o último modo),
      `create_layer_surface()` (`LayerConfig` validado, anchor,
      tamanho, exclusive_zone, keyboard, ack do `configure`,
      `layer_size`/`layer_closed`), `close_layer_surface()`,
      entrada via wl_seat/wl_pointer/wl_keyboard traduzida para
      `InputEvent` (keycodes evdev; keysym via xkbcommon é Fase 4),
      `roundtrip()`/`dispatch_pending()`/`take_input_events()`.
- [x] Fase 3 — dependências escolhidas e registradas (ADRs 0006 e
      0007): cosmic-text =0.14.2 (sem fontconfig, com swash),
      glow 0.16.0, khronos-egl 6.0.0 (feature `dynamic`, dlopen).
      Versões resolvidas no `Cargo.lock`: cosmic-text 0.14.2,
      fontdb 0.16.2, rustybuzz 0.14.1, swash 0.2.10, ttf-parser
      0.21.1, glow 0.16.0, khronos-egl 6.0.0, libloading 0.8.9.
      MSRV do workspace continua 1.75; **build e testes
      verificados com Rust 1.85.1** (o do Debian 13) — ver
      "Evidência".
- [x] Fase 3 — `polvo-renderer`: cena estendida (`Clear`,
      `FillRect` com raio, `Gradient`, `Border`, `Shadow`,
      `Image` por `Arc` com hash de conteúdo, `Text` com
      `max_width` e alinhamento), `Color::blend_over`,
      `Gradient::color_at`, `Image::id()` (FNV-1a),
      `Animation`/`Easing` (matemática pura, sem tempo real),
      `merge_damage`/`merge_damage_into` (fusão de dano),
      trait `Renderer` estendida (`resize`, `scale_factor`,
      `logical_size`, `measure_text`, `set_visible`,
      `draw_damaged`).
- [x] Fase 3 — `polvo-text` (novo crate): motor de texto sobre o
      cosmic-text — `measure` real, `layout` com shaping
      (rustybuzz) e rasterização (swash), cache de layout por hash
      (cap 256, sem alocar `String` por chamada; confere o texto
      original contra colisão), glifos de máscara e coloridos
      (emoji), quebra de linha por `max_width`. Falha limpa sem
      fonte no sistema.
- [x] Fase 3 — `polvo-renderer-software`: cantos arredondados,
      transparência (blend com caminho rápido para destino opaco,
      erro ≤ 1 LSB, testado), gradientes lineares, bordas,
      sombras com box blur real (3 passes, buffer reutilizado),
      imagens (vizinho mais próximo), texto, HiDPI
      (`set_scale_factor`), dano parcial (`draw_damaged`) e
      **0 alocações por quadro após o aquecimento** (medido).
- [x] Fase 3 — `polvo-renderer-gles`: EGL por dlopen + GLES2
      (glow), um único programa GLSL ES 1.00 (sólido, gradiente,
      textura, borda; SDF de caixa arredondada com 1 px de AA;
      teste garante ausência de GL3), quads agrupados por
      `(modo, textura)` num único VBO por quadro, cache de
      texturas por hash (cap 64), atlas de glifos 512×512 (shelf
      packing), vsync (`eglSwapInterval(1)`), dano parcial via
      `eglSwapBuffersWithDamageKHR` quando a extensão existe e a
      config tem swap preservado, sombra aproximada por 4 camadas,
      `new()` (pbuffer) e `new_from_wayland()` (superfície de
      janela, `unsafe` com `# Safety`; nulo é erro).
- [x] Fase 3 — benchmarks iniciais (`docs/benchmarks/fase3.md` +
      `cargo run --release -p polvo-renderer-software --example
      bench`): painel 0,271 ms, grade 27,9 ms (8,3 ms sem
      sombras), estresse 22,3 ms, texto 0,717 ms, dano 0,017 ms,
      `measure` 2,52 µs (quente) / 85,5 µs (frio), 0 alocações por
      quadro em todos os cenários.
- [x] `cargo build` OK, 0 warnings. `cargo test`: **72 testes
      aprovados, 0 falhados** (polvo-renderer 10, polvo-text 6,
      polvo-renderer-software 15, polvo-renderer-gles 11,
      polvo-wayland 12, demais 18).
- [x] `cargo clippy --all-targets -- -D warnings`: OK, 0 erros
      (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` atualizado (1106 linhas). MSRV 1.75
      preservado; build+teste+clippy verificados com Rust 1.85.1.
- [x] `polvo-core`, `polvo-config`, `polvo-ipc`,
      `polvo-session`, `polvo-system`, `polvo-shell`,
      `apps/polvo-settings`, `apps/polvo-runner`: sem mudança
      funcional na Fase 3 (só o teste `version_is_set` do
      polvo-core, ajustado para o clippy 1.85).
- [x] Docs: ADRs 0006 (texto) e 0007 (GLES), benchmarks da Fase 3,
      este STATUS.
- [x] Fase 4 — ADR 0008 (shell): arquitetura lógica pura + borda
      Wayland fina, correção do protocolo IPC, TZif em std puro,
      keycodes evdev, `.desktop` real, indicadores sysfs, favoritos
      no TOML, lista do que é explicitamente não-implementado.
- [x] Fase 4 — `polvo-ipc` reescrito para o protocolo real do Niri
      (`niri-ipc` 25.2.0, conferido em docs.rs): eventos com tagging
      externo (`{"WindowOpenedOrChanged": {"window": {...}}}`),
      `Window`/`Workspace`/`KeyboardLayouts` fiéis, `Request`/`Reply`
      (`{"Ok": ...}`/`{"Err": ...}`), ações (`FocusWindow`,
      `CloseWindow`, `FocusWorkspace`, `MoveWindowToWorkspace`),
      `NiriClient` (event stream não-bloqueante + `poll_events`,
      `reconnect` com backoff de 5 s) e `request_once`/`send_action`
      (one-shot). Parse tolerante (campo/variante desconhecida não
      é erro). A Fase 1 esperava `{"Event": "..."}` — formato que
      **não existe** no Niri; corrigido e coberto por teste.
- [x] Fase 4 — novo crate `polvo-apps`: parse real de `.desktop`
      (só `[Desktop Entry]`, `Name[pt_BR]`/`[pt]` antes da base,
      `Exec` com códigos de campo removidos e aspas respeitadas,
      `NoDisplay`/`Hidden`/`OnlyShowIn`/`NotShowIn`/`TryExec`/
      `Type` respeitados), `Catalog::scan` (`/usr/share/applications`,
      `~/.local/share/applications`, export Flatpak, `XDG_DATA_DIRS`;
      `needs_rescan` por mtime), `IconResolver` (hicolor + pixmaps;
      PNG decodificado de verdade via crate `png` 0.17; SVG sem
      decode — fallback de inicial), `SearchIndex` (normalização +
      dobra de acentos pt-BR, pontuação determinística) e `launch`
      (argv do `Exec`, stdio nulo; `Terminal=true` via `foot`, com
      erro honesto sem ele).
- [x] Fase 4 — `polvo-config`: `favorites: Vec<String>` (ids
      `.desktop`), `config_path()` (`XDG_CONFIG_HOME`/`~/.config`),
      `load_or_default()` e `save()` (temporário + rename).
- [x] Fase 4 — `polvo-system::indicators`: bateria
      (`/sys/class/power_supply/BAT*`), rede
      (`/sys/class/net/*/operstate`, exceto `lo`), áudio (socket
      PipeWire/Pulse em `$XDG_RUNTIME_DIR`); sem hardware/serviço
      o resultado é `Unavailable` (o painel mostra "indisponível").
      Leitores parametrizados para teste com sysfs falso.
- [x] Fase 4 — `polvo-shell`: `clock` (TZif v2 em std puro +
      data civil + pt-BR; UTC sem arquivo de fuso),
      `keys` (evdev → tecla, keycodes conferidos em
      `/usr/include/linux/input-event-codes.h`; ABNT2 fora da
      tabela fica `Unknown` — xkbcommon é Fase 5), `theme`
      (dark/light), `panel` (relógio real, indicadores, título da
      janela focada, "sem compositor" sem IPC; só "Atividades" e
      "Config" são botões), `dock` (favoritos + rodando, indicador
      de aberto, foco/ciclo, botão direito alterna favorito e
      persiste), `overview` (workspaces, cartões sem miniatura —
      o Niri não fornece —, busca, foco/fechar/mover via IPC),
      `grid` (resultados reais, categorias listadas, favorito com
      ponto), `search` global (apps + ações com estado; pendentes
      marcadas "Fase 5/6" e sem execução), `Shell` (aplica eventos,
      `tick` com reconexão, cenas) e `run()` (loop Wayland).
- [x] Fase 4 — `polvo-wayland`: `present_shm` (arquivo temporário
      + `wl_shm_pool` + `wl_buffer` Argb8888, `release` rastreado,
      máx. 3 buffers vivos), `raw_display_ptr()` /
      `raw_surface_ptr()` (feature `system` do `wayland-client`).
- [x] Fase 4 — `run()`: painel + dock (uma `Client` por
      superfície), overlay sob demanda (Overview/Grid/
      QuickSettings/About, teclado exclusivo), backend GLES
      primeiro com fallback software + shm, redesenho só quando
      sujo, `sleep` de 16 ms quando ocioso. Quick settings e About
      são overlays honestos (linhas "Fase 5/6", sem toggle falso).
- [x] Fase 4 — `polvo-runner` virou CLI real (`--list`, busca,
      `--id`, códigos de saída 0/1).
- [x] `cargo build` OK, 0 warnings. `cargo test`: **173 testes
      aprovados, 0 falhados** (polvo-apps 30, polvo-shell 52,
      polvo-ipc 13, polvo-wayland 13, polvo-config 8,
      polvo-system 9, demais 48).
- [x] `cargo clippy --all-targets -- -D warnings`: OK, 0 erros
      (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` atualizado (crate `png` 0.17.16). MSRV 1.75
      preservado; build+teste+clippy verificados com Rust 1.85.1.
- [x] Binários verificados sem sessão: `polvo-shell` recusa sem
      Wayland (exit 1, erro claro) e falha limpo com display
      inexistente; `polvo-runner --list` lista os apps reais
      deste host; `polvo-runner --id inexistente` sai 1.
- [x] Fase 5 — dependências escolhidas e registradas (ADRs 0009 e
      0010): zbus =4.4.0 (puro Rust, sem libdbus; pin `=` porque
      5.x exige Rust 2024 e 6.x MSRV 1.89 > 1.85.1 do Debian 13),
      pipewire 0.8.0 + libspa 0.8 (bindings do libpipewire-0.3),
      xkbcommon 0.9.0 (bindings do libxkbcommon 1.6.0 do sistema),
      resvg =0.45.1 (puro Rust, usvg + tiny-skia), libc 0.2.178
      (só para `poll`/`pipe2`). `Cargo.lock` com 2766 linhas.
      MSRV 1.75 preservado.
- [x] Fase 5 — `polvo-system` cresce: `dbus` (`SystemBus`,
      `has_owner`, `proxy`, `TestBus` com barramento privado
      `dbus-daemon --session`; `value_string`/`value_bytes`
      porque o zvariant 4.2 não tem `TryFrom<&Value>` para
      `String`/`Vec<u8>`), `network` (NM: estado, Wi-Fi, redes,
      `AddAndActivateConnection` com `Dict` a/s → v; senha só
      vai ao NM, nunca armazenada/logada), `bluetooth` (BlueZ:
      adaptadores, dispositivos, parear/conectar), `power`
      (UPower: bateria, `net.hadess.PowerProfiles`), `polkit`
      (`CheckAuthorization` fail-closed, subject por nome único
      do barramento, flag `AllowUserInteraction`; senha nunca
      recebida/armazenada/simulada), `audio` (PipeWire:
      `MainLoop`+`Context`+`Core`+`Registry`, sinks
      `Audio/Sink`, volume linear por `SPA_PARAM_Props`,
      sink padrão via metadata `default.audio.sink`; Pulse
      detectado com `Unsupported` honesto — **fallback Pulse
      NÃO implementado**, ver ADR 0010), `watcher`
      (`SystemWatcher`: threads por serviço, `mpsc`, self-pipe,
      retentativa de 5 s; nunca falha sem barramento).
- [x] Fase 5 — `polvo-shell::keys`: `XkbTranslator` (keymap do
      compositor via evento `Keymap`, keycode evdev + 8,
      `key_get_one_sym` para especiais, F1–F12, compose state
      do locale para dead keys — `´`+`a` → `á` — e
      `State::update_key` por evento para o Shift valer na
      próxima tecla; tabela US como fallback sem keymap).
- [x] Fase 5 — `polvo-apps::icons`: `decode_svg` (resvg →
      pixmap pré-multiplicado → RGBA8 de alfa reto, proporção
      preservada, centralizado; `load_system_fonts` para
      `<text>`), `decode_icon` (PNG primeiro, SVG a 48 px) e
      `IconCache` ligado aos dois formatos.
- [x] Fase 5 — `polvo-wayland`: evento `Keymap` (fd lido, cap
      1 MiB), evento `Modifiers` (máscaras para o xkb),
      `prepare_read`/`poll_fd`/`read_events` (função associada,
      sem `&self` — o guard toma o `&Client`).
- [x] Fase 5 — `polvo-shell`: `Shell` ganha snapshots de
      sistema (rede/Bluetooth/áudio/energia, re-lidos a cada
      5 s e por evento do watcher), `start_system_watcher` /
      `drain_system_events` / `refresh_system` /
      `watcher_wake_fd`; quick settings mostra valores reais
      ou "indisponível" (somente leitura; toggles são Fase 6);
      `run()` com loop por poll (`prepare_read` → `poll` →
      `read_events` → `dispatch_pending`, timeout 1 s,
      sem o `sleep` de 16 ms) e keymap drenado das três
      superfícies.
- [x] `cargo build` OK, 0 warnings. `cargo test`: **220 testes
      aprovados, 0 falhados** (polvo-shell 57, polvo-system 44,
      polvo-apps 34, polvo-wayland 16, polvo-ipc 13,
      polvo-renderer 10, polvo-renderer-gles 11,
      polvo-renderer-software 15, polvo-config 8, polvo-core 3,
      polvo-session 3, polvo-text 6).
- [x] `cargo clippy --all-targets -- -D warnings`: OK, 0 erros
      (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` atualizado. MSRV 1.75 preservado; build+teste+
      clippy verificados com Rust 1.85.1 (o do Debian 13).
- [x] Fase 6 — `polvo-settings` como CLI real
      (`apps/polvo-settings`): `show`, `status`, `set theme|
      accent|animations|panel-height|dock-size|show-seconds`,
      `favorites list|add|remove`, `wifi|bluetooth|volume|mute|
      power-profile|brightness`, `lock`, `logout`; saídas 0 ok /
      1 erro de execução / 2 erro de uso. Reutiliza
      `polvo-config`, `polvo-apps`, `polvo-system`,
      `polvo-session`, `polvo-ipc` — nenhuma lógica duplicada.
- [x] Fase 6 — quick settings com toggles funcionais
      (`polvo-shell/src/quick_settings.rs`): Wi-Fi
      (`set_wireless_enabled`, novo), Bluetooth, Volume/Mudo,
      Brilho (stepper), Modo escuro (persiste e aplica ao
      vivo), Perfil de energia (ciclo balanced → power-saver →
      performance), Notificações, Bloquear, Sair — 10 linhas,
      cada ação executa de verdade via Fase 5 e registra o
      resultado em `quick_status`; sem serviço, a linha é
      "indisponível (motivo)" e não responde a clique.
- [x] Fase 6 — brilho (`polvo-system/src/brightness.rs`):
      sysfs `/sys/class/backlight`, primeiro dispositivo com
      `max_brightness > 0`; escrita devolve o erro do SO; sem
      backlight, indisponível com motivo (o caso deste host).
- [x] Fase 6 — central de notificações
      (`polvo-system/src/notifications.rs` +
      `polvo-shell/src/notifications.rs`): modelo
      `NotificationCenter` (histórico com cap de 50,
      `replaces_id`, agrupamento por app) + servidor D-Bus
      `org.freedesktop.Notifications` (zbus) com `Notify`/
      `CloseNotification`/`GetCapabilities`/
      `GetServerInformation` e sinais `NotificationClosed`/
      `ActionInvoked`; overlay no shell (ações, dispensar,
      limpar). Ver ADR 0011 — o mako do Polvo OS detém o nome
      no alvo.
- [x] Fase 6 — tela de bloqueio + sessão
      (`polvo-session/src/logind.rs`): `LogindSession::
      {current, lock, unlock, terminate, is_locked, info}`
      via logind; overlay `LockScreen` que só abre se o
      `Lock()` confirmar; `Action::Quit` no `polvo-ipc`
      (logout principal pelo Niri, `terminate()` como
      fallback). Ver ADR 0012 — sem senha, sem PAM próprio.
- [x] Fase 6 — temas e personalização:
      `Theme::from_config` com `accent` (teal/purple/orange/
      blue), `show_seconds` no painel, `dock_size` 32–128;
      recarga de config ao vivo a cada 5 s (tema/segundos
      aplicam sem reiniciar; painel/dock só no próximo início,
      com aviso no log).
- [x] Fase 6 — ADRs 0011 (notificações), 0012 (lock/sessão),
      0013 (quick settings/toggles). Nenhuma dependência nova
      de crates.io — só `zbus` (já no workspace) adicionado ao
      `polvo-session`.
- [x] `cargo build` OK, 0 warnings. `cargo test`: **261 testes
      aprovados, 0 falhados** (polvo-shell 69, polvo-system 62,
      polvo-apps 34, polvo-wayland 16, polvo-ipc 13,
      polvo-renderer 10, polvo-renderer-gles 11,
      polvo-renderer-software 15, polvo-config 10, polvo-core 3,
      polvo-session 7, polvo-settings 5, polvo-text 6).
- [x] `cargo clippy --all-targets -- -D warnings`: OK, 0 erros
      (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` inalterado por dependências (só `zbus`,
      já presente, ganhou um dependente). MSRV 1.75 preservado;
      build+teste+clippy verificados com Rust 1.85.1.
- [x] Fase 7 — compatibilidade (ver ADR 0014 e
      `docs/compatibility/matrix.md`): inventário real de apps
      deste host (6 `.desktop`, 1 visível: LibreOffice; lançamento
      real com `soffice.bin` vivo ≥ 10 s, RSS ~94 MB, sem display;
      `vim` escondido por `TryExec`, demais por `NoDisplay` —
      correto pela spec), ícones PNG/SVG reais decodificados,
      busca por nome, notificações no barramento privado,
      portal/clipboard/DnD/XWayland/suspensão verificados como
      ausentes ou não implementados. Escala fracionária
      (`wp_fractional_scale_v1` + `wp_viewporter`, feature
      `staging` do `wayland-protocols` 0.32.9 — sem dependência
      nova), saída primária determinística, `set_scale_factor`
      no trait `Renderer` (software + GLES), refresh de escala
      em `resize_if_needed`, `logical_size` corrigido para
      escalas < 1, `set_buffer_scale` no fallback inteiro.
- [x] `cargo build` OK, 0 warnings. `cargo test`: **267 testes
      aprovados, 0 falhados** (polvo-shell 69, polvo-system 62,
      polvo-apps 34, polvo-wayland 21, polvo-ipc 13,
      polvo-renderer 10, polvo-renderer-gles 11,
      polvo-renderer-software 16, polvo-config 10, polvo-core 3,
      polvo-session 7, polvo-settings 5, polvo-text 6).
- [x] `cargo clippy --all-targets -- -D warnings`: OK, 0 erros
      (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` atualizado (feature `staging` do
      `wayland-protocols`, mesma versão 0.32.9). MSRV 1.75
      preservado; build+teste+clippy verificados com Rust 1.85.1.
- [x] Fase 8 — cache de sprites de sombra
      (`polvo-renderer-software`): chave (largura, altura, raio,
      blur), cap de 8 sprites (LRU) e só sprites de até 256 KiB;
      composição de sombra por fatias de linha (sem `y * width +
      x` por pixel). Medido antes/depois no mesmo host (ver
      `docs/benchmarks/fase8.md`): grade 29,106 → 11,9 ms
      (−59%), estresse 22,429 → 11,6–12,0 ms (−47%), 0
      alocações/quadro mantido; pior caso (24 sombras distintas)
      27,3–27,7 ms, igual ao caminho antigo, com 24 alocações
      de churn documentadas. ADR 0015.
- [x] Fase 8 — bench estendido (`examples/bench.rs`): grade com
      sombras variadas (pior caso do cache), sessão longa (1.000
      quadros da grade, RSS delta 0 KiB) e resize repetido (100
      ciclos, RSS +1.844 KiB — um framebuffer de reserva retido
      pelo alocador, não vazamento).
- [x] Fase 8 — sessão longa simulada (`polvo-shell --example
      long-session`, novo): `Shell` real, 720 ticks a ~60 Hz
      (média 166 µs, p95 253 µs, máx 2,4 ms; 57 s: média 187 µs,
      p95 287 µs, máx 10,5 ms no tick de refresh de 5 s), painel
      redesenhado só 4× em 57 s, RSS do repouso +1,2 MiB em
      11,5 s e em 57 s (estabiliza, não cresce por ciclo), grade
      real 6,3 ms/quadro, overview 5,3 ms/quadro, IPC sem socket
      falhando limpo com backoff de 5 s.
- [x] Fase 8 — startup medido (melhor de 5, cache quente):
      `polvo-runner --list` 2,2 ms / ~11,5 MiB maxRSS,
      `polvo-settings show` 2,9 ms / ~11,6 MiB, `polvo-shell`
      2,5 ms / ~11,6 MiB (falha rápida sem Wayland, exit 1).
- [x] Fase 8 — reconexão IPC contra socket real (teste
      `event_stream_survives_server_drop_and_reconnects`):
      servidor Niri falso, evento recebido, EOF, `reconnect()`
      reconecta e volta a receber eventos. Correção de bug real
      (ver "Correções feitas para fechar a Fase 8"): no EOF, o
      `poll_events` descartava eventos já lidos em `pending`;
      agora os devolve e marca a conexão caída — e o `tick` do
      shell verifica `is_connected()` após `Ok` (teste
      `shell_tick_marks_ipc_dead_when_server_drops`).
- [x] `cargo build` OK, 0 warnings. `cargo test`: **273 testes
      aprovados, 0 falhados** (polvo-shell 70, polvo-system 62,
      polvo-apps 34, polvo-wayland 21, polvo-ipc 14,
      polvo-renderer 10, polvo-renderer-gles 11,
      polvo-renderer-software 20, polvo-config 10, polvo-core 3,
      polvo-session 7, polvo-settings 5, polvo-text 6).
- [x] `cargo clippy --workspace --all-targets -- -D warnings`:
      OK, 0 erros (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs.
- [x] `Cargo.lock` inalterado (nenhuma dependência nova). MSRV
      1.75 preservado; build+teste+clippy verificados com Rust
      1.85.1.
- [x] Fase 9 — empacotamento (ver ADR 0016 e
      `docs/installation.md`): `.deb` 0.1.0-1 montado e
      verificado; dependências runtime conferidas nome a nome no
      índice do trixie (com duas correções em relação ao rascunho:
      `libpipewire-0.3-0t64` — o nome sem `t64` não existe — e
      `niri` como `Recommends`, pois não está no trixie); sessão
      Wayland com lançador (`niri --session --config ...`),
      `niri-polvo.kdl` (snapshot do config do Polvo OS) e
      `polvo.desktop` validado; exemplo de config validado por
      `polvo-settings show`; sem `postinst`/`prerm` e sem unidade
      systemd instalada (decisões na ADR 0016); instalação,
      execução e remoção provadas num chroot Debian 13 isolado.
- [x] Fase 9 — `cargo build --release --locked` OK, 0 warnings
      (stable 1.100.1 e Rust 1.85.1). `cargo test --workspace`:
      **273 testes aprovados, 0 falhados** (idem nas duas
      toolchains; 27 suítes "test result: ok").
- [x] Fase 9 — `cargo clippy --workspace --all-targets -- -D
      warnings`: OK, 0 erros (stable 1.100.1 **e** 1.85.1).
- [x] Fase 9 — `cargo fmt --check`: OK, 0 diffs (stable 1.100.1
      **e** 1.85.1).
- [x] Fase 9 — `Cargo.lock` inalterado (nenhuma dependência
      nova). MSRV 1.75 preservado; build+teste+clippy verificados
      com Rust 1.85.1.
- [x] Fase 10 — dependências escolhidas e registradas (ADRs 0017
      e 0018): Smithay `=0.7.0` (release mais nova no crates.io,
      2025-06-24; edition 2021, rust-version 1.80.1 — cabe no
      1.85.1 do Debian 13; o `master` subiu o MSRV para 1.87, por
      isso o pin é por versão, não por git), features mínimas
      (`backend_drm`, `backend_gbm`, `backend_libinput`,
      `backend_udev`, `backend_session_libseat`, `backend_egl`,
      `renderer_gl`, `wayland_frontend`, `desktop`; sem winit/x11/
      vulkan/pixman/multi/glow/xwayland — justificativa na ADR
      0017). `Cargo.lock` com 3267 linhas: smithay 0.7.0, drm
      0.14.1, gbm 0.18.0, input 0.9.1, libseat 0.2.4, udev 0.9.3,
      wayland-server 0.31.14, wayland-protocols-misc 0.3.9,
      `xkbcommon` em duplicata (0.8.0 para o Smithay + 0.9.0 do
      workspace — o Smithay pede `0.8.0`, que não aceita 0.9.0).
      MSRV do workspace continua 1.75 (o piso real de build passa
      a ser 1.80.1 por causa do Smithay, abaixo do 1.85.1).
- [x] Fase 10 — `libgbm-dev` no sysroot durável `./.sysroot`
      (download + extração do `.deb` 25.2.8 do arquivo Ubuntu,
      NADA instalado no sistema — mesmo padrão das Fases 5/6):
      `gbm.h`, `libgbm.so`, `gbm.pc` + o runtime `libgbm.so.1`
      (o symlink sozinho não linka: o `ld` precisa do arquivo).
      Sem isto, o `gbm-sys` não linka (`-lgbm`) e o `build.rs` do
      Smithay não sonda os modificadores GBM.
- [x] Fase 10 — novo crate `polvo-compositor` (lib + bin
      `polvo-compositor`): `output` (modos, escala em 1/120,
      primária = menor nome, `pick_mode`), `window` (abre/fecha/
      foca/move, no máximo uma focada, `defocus`), `workspace`
      (política estilo Niri: dinâmicos por saída, um vazio por
      saída mantido, poda de vazios, índice 1-based por saída),
      `input` (keycodes evdev, modificadores, ponteiro com clamp),
      `surface` (toplevel xdg, layer-shell com camadas, popup,
      subsuperfície; `map`/`unmap`), `session` (reusa
      `polvo-session::LogindSession`; seat de `XDG_SEAT` ou
      `"seat0"`), `xwayland` (máquina de estado + detecção do
      binário + `build_command` com os args estáticos conferidos
      no `XWayland::spawn` do Smithay 0.7.0; plano de integração
      e o que falta documentados no módulo).
- [x] Fase 10 — `backend` Smithay real: `probe_drm()` (abre
      `/dev/dri/card0..3`, `drm::Device` + `control::Device`,
      conectores e modos → `OutputState`), `open_gbm()`
      (`GbmAllocator` `RENDERING | SCANOUT`), `init_egl()`
      (`EGLDisplay::new` + `EGLContext::new` +
      `GlesRenderer::new`), `open_session()` (libseat),
      `open_udev()` (`UdevBackend::new` + `device_list()`),
      `open_libinput()` (`Libinput::new_with_udev` com
      `LibinputSessionInterface` + `LibinputInputBackend::new`),
      `probe_all()` com `ProbeReport` por subsistema. Tudo falha
      limpo sem GPU/serviço (`Error::Compositor`, variante nova
      no `polvo-core`).
- [x] Fase 10 — `polvo-compositor --probe` real neste host
      (stable 1.100.1 **e** 1.85.1, saídas idênticas):
      `drm: indisponível (sem /dev/dri/card*)`, `gbm/egl:
      indisponível (sem DRM)`, `sessão: disponível (sessão
      libseat criada)`, `udev: disponível (0 GPU(s) no seat
      seat0)`, `libinput: disponível (contexto libinput criado)`.
      Sem argumento, o binário tenta iniciar e sai 1 com
      mensagem clara; `--help`/`--version`/argumento inválido
      (exit 2) verificados.
- [x] Fase 10 — migração do shell (ADR 0019): trait
      `WindowManager` no `polvo-ipc` (`connect_event_stream`,
      `is_connected`, `poll_events`, `reconnect`, `send_action`,
      `backend_name`); `NiriClient` implementa delegando aos
      métodos que já existiam; `Shell.niri` virou
      `Box<dyn WindowManager>` (default Niri) com
      `set_window_manager`/`window_manager_name`; os 5 pontos de
      ação (`focus/close_window`, `focus/move_workspace`,
      `logout`) passam a chamar `self.niri.send_action(...)`.
      `LocalWindowManager` implementa o trait sobre o
      `Compositor` em memória (conecta sempre, sintetiza
      `WindowsChanged`/`WorkspacesChanged` como o Niri ao
      conectar, aplica as 5 ações + `Quit` marcando
      `shutdown_requested`). Teste com gerenciador falso no
      shell prova o roteamento (4 ações registradas pelo falso,
      nenhuma tocou o Niri). `polvo-settings logout` continua no
      Niri (pendência registrada na ADR 0019).
- [x] `cargo build --workspace` OK, 0 warnings. `cargo test
      --workspace`: **308 testes aprovados, 0 falhados** (Fase 9:
      273; +33 do `polvo-compositor`, +1 do trait no `polvo-ipc`,
      +1 do roteamento no `polvo-shell`; idem nas duas
      toolchains).
- [x] `cargo clippy --workspace --all-targets -- -D warnings`:
      OK, 0 erros (stable 1.100.1 **e** 1.85.1).
- [x] `cargo fmt --check`: OK, 0 diffs (stable 1.100.1 **e**
      1.85.1).
- [x] Fase 10 — `cargo +1.85.1` só passou após pinar o
      `calloop`: o resolver pegou 0.14.5 (edition 2024,
      rust-version 1.86.0 > 1.85.1 do Debian 13);
      `cargo update -p calloop --precise 0.14.4` (rust-version
      1.71.1, edition 2018). Pin registrado no `Cargo.lock` e
      nesta lista — se o resolver subir o calloop de novo, o
      build 1.85.1 quebra com a mesma mensagem; o pin deve ser
      mantido até o alvo subir de Rust. MSRV 1.75 preservado;
      build+teste+clippy verificados com Rust 1.85.1.

## Correções feitas para fechar a Fase 10 (bugs reais, não provisórios)

1. **Faltava `impl ControlDevice for Card`:** o `probe_drm`
   implementava só `drm::Device` (trait base); os métodos
   `resource_handles`/`get_connector` vivem no
   `drm::control::Device` (o Smithay implementa os dois —
   `BasicDevice` + `ControlDevice` — em `backend/drm/device/
   fd.rs`). Erro `E0599` direto; corrigido com o segundo impl
   vazio.
2. **`connectors()` devolve `&Handle`:** o `get_connector`
   recebe `Handle` por valor — faltava o `*handle` (E0308).
3. **Borrow do `Compositor::move_window_to_workspace` e do
   `WorkspaceSet::prune_empty`:** o borrow imutável da janela/
   workspace vivia além da mutação (E0502). Corrigido copiando
   `workspace_id`/`output` antes de mutar — sem `clone` de
   estruturas inteiras e sem `unsafe`.
4. **Desfoque com id inválido:** a primeira versão do
   `activate_workspace` "desfocava" chamando `focus(u64::MAX)`
   (que devolve `false` sem mudar nada) — o foco ficava preso
   na janela do workspace anterior. Corrigido com o método
   real `WindowManagerState::defocus()` + teste.
5. **Link `-lgbm` não achado:** o symlink `libgbm.so` do
   `.deb` no sysroot apontava para `libgbm.so.1`, que não
   estava no sysroot (só no sistema). Copiado o runtime
   `libgbm.so.1.0.0` + `libgbm.so.1` para o sysroot.
6. **Clippy `doc_lazy_continuation` no `lib.rs`:** a linha
   `+ udev)` no início de uma linha de doc vira marcador de
   lista em Markdown; as continuações viraram erro. Reescrito
   o parágrafo sem `+` no início de linha. Nada silenciado com
   `#[allow]`.
7. **Teste intermitente do shell (pré-existente, achado na
   validação da Fase 10):** `shell_run.rs` tinha DOIS `static
   ENV_LOCK` separados (um por teste) e o teste
   `shell_tick_without_niri_is_stable` não travava nada — ele
   podia roubar a única conexão do servidor Niri falso do
   teste da Fase 8, que então falhava (~2 em 17 rodadas).
   Corrigido com UM lock compartilhado no `mod tests`, usado
   pelos três testes que tocam o ambiente (o sem-Niri agora
   remove `NIRI_SOCKET` sob o lock). 10/10 rodadas passam
   depois da correção (antes: 2 falhas em 17).

## Correções feitas para fechar a Fase 9 (bugs reais, não provisórios)

1. **Rascunho do `control` errado em quase tudo:** pedia `niri`
   como `Depends` (não-instalável no Debian puro — o Niri não
   está no trixie), `libpipewire-0.3-0` (nome inexistente no
   trixie; o certo é `libpipewire-0.3-0t64`), `libegl1`/`libgles2`
   /`dbus` como `Depends` (nada linka EGL/GLES/libdbus — EGL é
   dlopen, D-Bus é zbus puro Rust) e não listava fonte nenhuma
   (o shell falha sem fonte). Reescrito a partir do `ldd` +
   índice do trixie (ADR 0016).
2. **`dpkg-deb` recusou o staging:** o diretório `DEBIAN`
   herdou permissão 2770 do repo (setgid); o `dpkg-deb` exige
   0755–0775. O `build-deb.sh` agora normaliza os diretórios
   para 755 e o `control` para 644 antes de montar.
3. **`Installed-Size` ausente no primeiro `.deb`:** o
   `dpkg-deb --build` não o gerou sozinho. O script agora o
   calcula (`du` do staging, depois das cópias — a primeira
   versão calculava antes e daria 0) e o inclui no `control`.
4. **`polvo.desktop` com `Icon=polvo-desktop`:** o ícone não
   existe (`assets/` vazio). Linha removida — referenciar um
   ícone inexistente seria pior que não ter; o ícone fica para
   a identidade visual.
5. **Exemplo de config com comentário errado:** dizia que TOML
   inválido "é erro" de forma contraditória; o comportamento
   real (conferido em `shell.rs`): o shell avisa no log e usa os
   padrões; o `polvo-settings` devolve erro. Comentário
   corrigido e exemplo validado por `polvo-settings show`.
6. **Primeira tentativa do build 1.85.1 interrompida por restart
   do runtime:** sem log final e sem `/tmp/polvo-test9-185.log`
   (o build não tinha terminado). Reexecutado do zero após o
   restart: build release, testes e clippy OK com 1.85.1.

## Correções feitas para fechar a Fase 8 (bugs reais, não provisórios)

1. **Eventos perdidos no EOF do IPC:** o `poll_events`
   descartava eventos já lidos mas ainda não parseados em
   `pending` quando o EOF chegava (o `disconnect()` limpava o
   buffer). O teste de reconexão com socket real acusou (o
   evento pós-reconexão chegava junto com o fechamento e sumia).
   Corrigido: `mark_failed()` (marca a queda sem limpar
   `pending`) + `parse_pending()` extraído; no EOF/erro, os
   eventos pendentes são devolvidos e a conexão é marcada como
   caída — o chamador verifica `is_connected()` após `Ok`.
2. **Painel "conectado" para sempre:** com a correção 1, o
   `tick` do shell podia receber `Ok(eventos)` com a conexão já
   morta e não marcar a queda (só o braço `Err` marcava). Agora
   o braço `Ok` também verifica `is_connected()` e marca
   `ipc_connected = false` + backoff. Sem isto, o shell nunca
   tentaria reconectar após um EOF junto com evento.
3. **Clippy no exemplo `bench`:** casts `as i32` desnecessários
   nas coordenadas da cena de sombras variadas (2×
   `unnecessary_cast`). Removidos; nada silenciado com
   `#[allow]`.

## Correções feitas para fechar a Fase 7 (bugs reais, não provisórios)

1. **Saída da layer-surface era arbitrária:** `create_layer_surface`
   pegava `output_proxies.values().next()` (ordem do `HashMap`),
   que podia divergir da saída usada para escala/tamanho
   (`outputs_sorted().first()`). Agora `primary_output_proxy()`
   usa o menor nome de registry — a mesma saída dos dois lados —
   com teste (`primary_output_is_smallest_registry_id`).
2. **Sem escala fracionária:** só existia a escala inteira do
   `wl_output`. Implementado `wp_fractional_scale_v1` +
   `wp_viewporter` (feature `staging` do `wayland-protocols`
   0.32.9, já pinado; Niri anuncia desde 0.1.7, e o 26.04 do
   Polvo OS também): `preferred_scale` (1/120), viewport com
   destino lógico no `configure`, `effective_scale()` com a
   decisão pura em `pick_effective_scale` (a fracionária só vale
   com os dois objetos criados — sem viewporter ela seria exibida
   errada).
3. **Buffer HiDPI sem `set_buffer_scale` nem viewport:** no
   caminho inteiro, o buffer em px físicos seria exibido no
   tamanho físico (painel com o dobro da largura em saída 2x).
   Agora o fallback inteiro chama `surface.set_buffer_scale`.
4. **Escala congelada na criação:** `resize_if_needed` nunca
   re-lia a escala. Agora re-lê `effective_scale()` a cada
   iteração e aplica via `Renderer::set_scale_factor` (novo
   método do trait, implementado no software e no GLES) quando
   muda, forçando o redesenho.
5. **`logical_size` quebrava escalas < 1:** o `max(1.0)` tratava
   0.5 como 1.0. O guarda agora é `s > 0.0 ? s : 1.0` (só contra
   divisão por zero). Teste cobre 1.5, 0.5 e inválidos.
6. **Método inerente sombreando o trait:** o `set_scale_factor`
   inerente do `SoftwareRenderer` foi removido; só existe o do
   trait (os dois chamadores já importam `Renderer`). Nada
   silenciado com `#[allow]`.

## Correções feitas para fechar a Fase 6 (bugs reais, não provisórios)

1. **Bug real achado pelo clippy (`never_loop`)** em
   `polvo-system::brightness::read_level`: o `?` dentro do laço
   abortava o snapshot inteiro quando o primeiro dispositivo
   não tinha `max_brightness` válido, em vez de tentar o
   próximo. Corrigido com `let ... else { continue }` e
   coberto por teste novo
   (`snapshot_skips_invalid_device_for_next`).
2. **`SessionState::from_str` → `from_logind`** (clippy
   `should_implement_trait`): o método não implementa o trait
   `FromStr` e é infalível (desconhecido → `Unknown`); renomeado
   para não confundir com o trait.
3. **`NotificationService: Default`** (clippy
   `new_without_default`): `impl Default` delegando para `new()`.
4. **Limpeza de lints** (clippy 1.100.1): `manual_range_contains`
   no hit-test da central, closures redundantes em `shell.rs`
   (3×, `.map(NetworkManager::new)` etc.),
   `doc_lazy_continuation` em `theme.rs`, `byte_char_slices`
   no teste do `shell_run.rs`. Nada silenciado com `#[allow]`.

## Correções feitas para fechar a Fase 3 (bugs reais, não provisórios)

1. **Gradiente horizontal com cor única por linha:** o fast path
   de gradiente alinhado ao eixo só vale para o vertical (`t`
   constante na linha); o horizontal varia `t` ao longo de x e
   precisa do loop por pixel. Teste `gradient_endpoints_match`
   acusou.
2. **Borda preenchendo a linha inteira fora do vão interno:**
   quando a linha não cruza o retângulo interno, o vão era
   `(ox0, ox0)` e o segundo preenchimento cobria tudo. Corrigido
   para `(ox1, ox1)`; o teste estava com a expectativa errada
   para o pixel (8,8) — com borda de 2 px, ele *é* borda.
3. **Assinaturas do khronos-egl 6.0.0 / glow 0.16.0:** 
   `get_platform_display` retorna `Result` (não `Option`);
   `create_platform_window_surface` recebe `&[Attrib]`;
   `query_string` recebe `Option<Display>` e devolve `&CStr`;
   `PixelUnpackData::Slice` recebe `Option<&[u8]>`;
   `EGL_PLATFORM_WAYLAND_KHR` não é exportado (definido local,
   0x31D8).
4. **`measure_text` precisa de `&mut self`:** o cache de layout
   do motor de texto é mutável; a trait mudou de `&self` para
   `&mut self` (o shell já tem `&mut dyn Renderer` ao desenhar).
5. **Alocações por quadro no caminho quente:** o cache de layout
   alocava uma `String` por rótulo por quadro (24× na grade).
   Virou chave por hash FNV com conferência do texto original;
   `merge_damage` ganhou versão `merge_damage_into` com buffer
   reutilizado. Bench prova 0 alocações/quadro.
6. **Blend translúcido lento:** o `clear` com alfa 220 custava
   ~20 ms em 2M px (divisões por pixel). Caminho rápido para
   destino opaco (paralelo, sem divisão, erro ≤ 1 LSB, testado):
   grade 46,8 → 27,9 ms, painel 0,73 → 0,27 ms.
7. **Clippy:** `type_complexity` no `rasterize` (virou struct
   `RasterizedGlyph`); `not_unsafe_ptr_arg_deref` no
   `new_from_wayland` (virou `unsafe fn` com `# Safety`);
   `manual_slice_size_calculation`; `unnecessary_cast`;
   `manual_div_ceil`; e o teste `version_is_set` do polvo-core
   (lint `const_is_empty` do clippy 1.85). Nada silenciado com
   `#[allow]`.

## Correções feitas para fechar a Fase 4 (bugs reais, não provisórios)

1. **Protocolo IPC da Fase 1 estava errado:** `parse_event`
   esperava `{"Event": "WindowOpenedOrChanged"}` — esse formato
   não existe no Niri. O real (conferido na fonte do `niri-ipc`
   25.2.0) é tagging externo (`{"WindowOpenedOrChanged": {...}}`).
   Reescrita completa do `polvo-ipc`, com teste que prova que o
   formato antigo vira `Unknown` e nunca um evento tipado.
2. **Ícones: tamanho `48` não existe no hicolor:** o caminho é
   `48x48/apps/`, não `48/apps/`. O teste com o ícone real do
   LibreOffice acusou.
3. **`TryExec` esconde apps sem binário:** o `vim.desktop` existe
   neste host, mas `/usr/bin/vim` não — o catálogo o esconde
   (correto pela spec). Testes ajustados para não presumir o
   binário instalado.
4. **Pontuação da busca:** "contém" no meio da palavra valia mais
   que prefixo de palavra ("edi" casava "editor" com 40 em vez de
   45). Ordem corrigida: prefixo de palavra > contém.
5. **Dock com rótulo sob o ícone estourava os 64 px:** rótulos
   removidos (o dock é só ícones, como no GNOME); o nome aparece
   na grade/overview.
6. **Clippy:** `unnecessary_map_or` (`is_some_and`),
   `unnecessary_sort_by` (3×, `sort_by_key`) e
   `large_enum_variant` (2×: `GlobalResult::App` e
   `SurfaceRenderer` com `Box`). Nada silenciado com `#[allow]`.
7. **Civil/epoch nos testes do relógio:** os valores de dias
   (20795 para 2026-12-08) e epoch (1796752800 para 18:00 UTC)
   foram conferidos com `date`, não calculados de cabeça.

## Correções feitas para fechar a Fase 5 (bugs reais, não provisórios)

1. **Loop da Fase 4 nunca lia o socket Wayland:** só
   `dispatch_pending()` (que despacha o já lido). Conferido na
   fonte do `wayland-backend` 0.3.17. Corrigido pelo loop por
   poll (ADR 0010).
2. **`key_get_utf8` não compõe dead keys:** o teste ABNT2
   provou (`´`+`a` saía `a`). A composição é do compose state
   do xkbcommon (ADR 0010).
3. **Estado xkb não sabia do Shift:** o Shift só chegava via
   evento `Modifiers` do compositor; a tecla seguinte saía
   sem maiúscula. Corrigido com `State::update_key` por
   evento de tecla.
4. **zvariant 4.2:** `OwnedValue` é struct (não o enum
   `Value`); `TryFrom<&Value>` não existe para `String`/
   `Vec<u8>` (só por valor, via `try_clone`); `Signature`
   é struct (`from_static_str_unchecked("s"/"v")`, não
   `Signature::Str/Variant`); `Dict::new` recebe `Signature`
   por valor; `v.clone()` em `&OwnedValue` clonava a
   referência (o `try_into` falhava). Helpers
   `value_string`/`value_bytes` em `dbus.rs`.
5. **xkbcommon 0.9:** `ContextFlags`/`KeymapFormat`/
   `KeymapCompileFlags` são `u32` (constantes
   `CONTEXT_NO_FLAGS`, `KEYMAP_FORMAT_TEXT_V1`,
   `KEYMAP_COMPILE_NO_FLAGS`); `Keymap`/`State` não têm
   `Debug` (impl manual).
6. **libspa-sys precisa de libclang (bindgen):** o host não
   tinha; sysroot local em `/tmp/pw-sysroot` com os .debs do
   cache do apt (`libpipewire-0.3-dev`, `libspa-0.2-dev`) e
   libclang1-18 + libllvm18 baixados do arquivo Ubuntu
   (extraídos, não instalados) — ver "Erros conhecidos" 4.
   Sem instalar nada no sistema.
7. **Clippy:** `type_complexity` (alias `NodeEntry`),
   `collapsible_match` (guarda no match de metadata),
   `for_kv_map` (`objects.values()`), `derivable_impls`
   (`#[derive(Default)]` no `XkbTranslator`). Nada
   silenciado com `#[allow]`.

## Limite honesto da Fase 5

Provado aqui (lógica + testes sem serviços + compilação/linkagem):

- Parse de propriedades D-Bus (NM/BlueZ/UPower/Polkit) contra
  mocks `#[zbus::interface]` e barramento privado
  (`dbus-daemon --session`): snapshots, parse de AP/dispositivo/
  bateria, autorização Polkit (só a ação de teste é autorizada).
- PipeWire: parse/serialização de pods Props (volume/mudo),
  detecção de backend por socket, falha limpa sem servidor.
- xkb: keymap real ABNT2 (`ç`, `Ç`, `´`+`a` → `á`) e US
  montados dos dados `/usr/share/X11/xkb` do host; keymap
  inválido cai para a tabela US.
- SVG: decodificação de SVGs reais do host
  (libreoffice-startcenter, gvim) com pixels opacos e
  transparentes verificados; SVG inválido e tamanho inválido
  rejeitados.
- Poll: o mecanismo acorda com escrita no pipe e expira com
  timeout; watcher expõe wake fd mesmo sem barramento.
- Quick settings: sem serviços, mostra "indisponível" em
  todas as linhas (teste de cena).

**Não provado aqui (só no alvo):**

- Nenhum serviço real existe neste host: sem barramento do
  sistema, sem NM/BlueZ/UPower/PipeWire rodando. Os snapshots
  `available: false` são o comportamento real aqui, mas a
  conversa com cada serviço (nomes de interface, tipos de
  propriedade, `AddAndActivateConnection`, pareamento BlueZ,
  `CheckAuthorization`, volume/mudo PipeWire) só será provada
  na ISO do Polvo OS / hardware real. Os mocks provam o fio
  e o parse, não o comportamento do serviço real.
- Nenhuma tecla real do compositor: o keymap chega por evento
  `Keymap` que só existe numa sessão Wayland; o `take_keymap`
  e o `update_modifiers` só serão exercitados no Niri real.
- Nenhum evento Wayland real pelo loop por poll: o `poll()` +
  `read_events` com socket real só será provado na sessão.
- PulseAudio: `set_volume`/`set_mute` retornam `Unsupported`
  (honesto); no alvo, o PipeWire com `pipewire-pulse` cobre
  clientes Pulse pelo caminho primário.

## Limite honesto da Fase 6

Provado aqui (lógica + testes sem serviços + compilação/linkagem):

- Toggles contra mocks: `set_wireless_enabled` no mock NM
  (`WirelessEnabled` gravável com `Arc<AtomicBool>`); ações do
  shell falhando limpo sem serviços (Wi-Fi/Bluetooth/perfil
  "falhou", volume "sem sink", brilho "indisponível", lock sem
  logind não abre a tela, logout sem Niri registra erro).
- Brilho: sysfs falso (nível, sem max, dispositivo inválido
  pulado para o próximo); escrita com erro do SO devolvido.
- Notificações: modelo puro (ids, replace, cap de 50,
  agrupamento, ações) + servidor no barramento privado
  (`Notify`/`CloseNotification`/`GetCapabilities`/
  `GetServerInformation`, sinal `NotificationClosed(id, 3)`
  recebido por proxy com timeout de 5 s, e o round-trip
  `invoke_action` → sinal `ActionInvoked`); overlay no shell
  (cena/hit-test, dispensar, limpar, ações, estado vazio).
- Lock/sessão: mocks de Manager + Session no barramento
  privado (`Lock`/`Unlock` mudam o `LockedHint`, `info()`,
  falha limpa sem barramento); `Action::Quit` serializa o JSON
  do niri-ipc.
- `polvo-settings`: CLI real com HOME temporário (persistência,
  favoritos só com id do catálogo real, erro de cada ação sem
  serviço); `show`/`status` usam os mesmos snapshots do shell.
- Reload de config ao vivo por `apply_config_text` (tema e
  segundos aplicam; painel/dock só no restart, com log).

**Não provado aqui (só no alvo):**

- Nenhum toggle falou com o serviço real (sem NM/BlueZ/
  PipeWire/UPower/logind neste host). O `set_wireless_enabled`,
  `set_powered`, `set_volume`/`set_mute`, `set_profile`,
  `set_brightness` e o `Lock()`/`Unlock()` do logind só serão
  provados na ISO do Polvo OS / hardware real, com os serviços
  rodando.
- Nenhuma notificação real de app chegou ao servidor: sem
  barramento da sessão aqui. E no alvo, o mako detém o nome
  `org.freedesktop.Notifications` — nosso servidor só assume o
  nome se o mako não estiver rodando (decisão de empacotamento
  do Polvo OS, ver ADR 0011).
- O fluxo bloquear → tela → desbloquear nunca falou com o
  logind real; a recusa do `Unlock()` sem agente de
  autenticação na sessão é o comportamento esperado, não um
  bug a "corrigir" com auth própria (ver ADR 0012).
- Brilho nunca escreveu num backlight real; a escrita exige
  permissão (root/regra udev) e o erro do SO é devolvido.
- O relógio de 5 s do reload ao vivo é o do `tick`, não
  acelerado em teste; a recarga na sessão real só será provada
  no alvo.

## Limite honesto da Fase 7

Provado aqui (execução real ou testes sem sessão/serviço):

- Apps: catálogo real deste host (6 `.desktop`, 1 visível),
  `polvo-runner --list`/`--id`/busca com códigos de saída
  reais, lançamento real do LibreOffice (`soffice.bin` vivo
  ≥ 10 s, RSS ~94 MB) — sem janela, pois não há display; ícones
  PNG e SVG reais decodificados; `vim`/`qemu`/`python3.12`/
  `openjdk-21-java` escondidos corretamente (`TryExec`/
  `NoDisplay`).
- Notificações: servidor no barramento privado
  (`server_on_private_bus`) + modelo do centro; sem
  notificação real de app (sem barramento da sessão aqui).
- Ausências verificadas (não presumidas): sem `wl-copy`/
  `wl-paste`, sem portal, sem Flatpak, sem XWayland, sem
  Thunar/Epiphany/`foot`, sem NM/BlueZ/PipeWire/UPower, sem
  `/dev/dri`, sem `/sys/power`, `loginctl` sem barramento.
- Escalas: conversão 1/120, decisão de escala efetiva, saída
  primária determinística, `set_scale_factor` (software + GLES),
  `logical_size` com 1.5/0.5/inválidos, `resize` preservando a
  escala — tudo em testes de máquina de estado.

**Não provado aqui (só no alvo):**

- Nenhum `preferred_scale` real chegou e nenhum quadro foi
  apresentado: sem compositor, o `set_destination` do viewport
  e o `set_buffer_scale` nunca executaram no fio. A nitidez em
  1.5x, o tamanho correto do painel em 2x e o redesenho ao
  trocar de saída só serão provados na ISO do Polvo OS /
  hardware com Niri (2 monitores, escalas diferentes).
- Nenhum app GTK/Qt/Flatpak/X11 foi lançado ou exibido: não
  existem neste host. A grade mostrando Thunar/Epiphany, apps
  Flatpak via export e janelas X11 via xwayland-satellite só
  serão provados no alvo.
- Área de transferência e arrastar e soltar não existem no
  código (não implementados, não "não testados"): precisam de
  `wl_data_device` (+ `wl-clipboard` ou portal no alvo).
- Suspensão/retomada: nenhum código escuta `PrepareForSleep`;
  o comportamento após retomar (re-`configure` → redesenho,
  reconexão Wayland/Niri) é expectativa, não fato provado.

## Limite honesto da Fase 8

Provado aqui (medição real, sem GPU/sessão/serviços):

- Renderer por software: grade 29,1 → 11,9 ms/quadro, estresse
  22,4 → 11,6–12,0 ms, 0 alocações/quadro em todos os cenários
  reais, pixels idênticos com o cache quente (teste), sessão
  longa de 1.000 quadros com RSS delta 0 KiB, resize repetido
  sem vazamento (+1.844 KiB, um framebuffer de reserva).
- Shell simulado: 720/3.600 ticks a ~60 Hz (média 166/187 µs,
  p95 253/287 µs), painel redesenhado só 4× em 57 s, RSS do
  repouso estabilizado (+1,2 MiB em 11,5 s e em 57 s), grade e
  overview reais desenhados (6,3 e 5,3 ms/quadro com 1 app
  visível neste host), startup dos binários medido.
- IPC: reconexão contra socket Unix real (servidor Niri falso),
  eventos no EOF devolvidos e conexão marcada caída, painel
  marcando IPC caído no `tick`; sem serviços, snapshots
  `available: false` e toggles falhando limpo, sem pânico.

**Não provado aqui (só no alvo):**

- Nenhum quadro GLES foi desenhado/apresentado e nenhum fps no
  compositor foi medido: sem GPU, sessão Wayland ou Niri neste
  host. O ganho do cache de sombra vale só para o software; no
  GLES a sombra já era aproximação por camadas.
- Nenhuma latência tecla→quadro nem tempo de abertura da grade
  foi medido de ponta a ponta (sem compositor). Os 11,9 ms da
  grade sintética e os 6,3 ms da grade real são tempo de desenho,
  não latência de interação.
- CPU em repouso na sessão real: o tick simulado (~1,1% de um
  núcleo) não inclui o loop Wayland, o poll do socket nem o
  `present`.
- Sessão longa real (horas/dias) com serviços: a simulação cobre
  57 s de ticks + 1.000 quadros. Vazamento lento por ciclo de
  reconexão com serviços reais só aparece com NM/BlueZ/PipeWire
  rodando por horas no alvo.
- Multi-monitor, áudio, troca de workspace, cenários 8–10 da
  metodologia (`docs/benchmarks/README.md`): sem compositor nem
  serviços, não há o que medir aqui.

## Limite honesto da Fase 9

Provado aqui (pacote + chroot Debian 13 isolado, sem GPU/sessão):

- Dependências: `ldd` nos três binários release (só
  `libwayland-client`, `libpipewire-0.3`, `libxkbcommon`,
  `libc`/`libm`, `libgcc_s` + `libffi` transitivo); cada nome
  conferido na página do pacote no índice do trixie; `niri` e
  `libpipewire-0.3-0` conferidos como AUSENTES no trixie.
- `.deb`: `dpkg-deb --info` (Depends/Recommends/Suggests exatos),
  `dpkg-deb --contents` (10 arquivos), modos 755 nos três
  binários e no lançador (conferidos um a um, no `.deb` e no
  extraído), Installed-Size 19.977 KiB.
- Lançador: contra um `niri` falso no PATH, com os caminhos
  reais instalados no chroot — recebeu `niri --session --config
  /usr/share/polvo-desktop/niri-polvo.kdl` (exit 0); sem o
  arquivo de config, exit 1 com mensagem clara.
- Instalação real isolada: chroot Debian 13 (debootstrap
  minbase) + `dpkg -i` do `.deb` com o fecho de dependências do
  trixie (38 pacotes, 14 MB): `ii polvo-desktop 0.1.0-1`,
  `ldd` com tudo resolvido, binários rodando
  (`polvo-shell` exit 1 sem Wayland, `polvo-settings` honesto,
  `polvo-runner --list` vazio no minbase), `dpkg -r` limpo e
  reinstalação com exit 0.
- `polvo.desktop` validado manualmente (sem
  `desktop-file-validate` neste host): chaves obrigatórias,
  `Type=Application`, `Exec`/`TryExec` apontando para o lançador.

**Não provado aqui (só no alvo):**

- Nenhum login gráfico real: sem LightDM/GDM, Niri ou GPU neste
  host, a sessão "Polvo Desktop" nunca foi selecionada numa tela
  de login nem exibiu painel/dock. O lançador foi provado contra
  um `niri` falso; o Niri real com o `niri-polvo.kdl`, o
  `polvo-shell` subindo por `spawn-at-startup` e a volta para a
  sessão Niri só serão provados na ISO do Polvo OS / hardware
  real.
- O `debian/rules` NÃO foi executado via `debuild` aqui (falta o
  toolchain debhelper/cargo no host; a tarefa proíbe instalar):
  o `.deb` veio de `dpkg-deb --build` com staging. O caminho
  debhelper só será provado com o toolchain.
- O `apt-get install` direto DENTRO do chroot falhou por
  transporte do sandbox (o apt do chroot não conecta no proxy de
  egresso, embora o TCP até o proxy funcione lá e o `curl`
  funcione no host): as dependências foram baixadas no host e
  instaladas com `dpkg -i` no chroot. A resolução foi provada
  pelo próprio apt do chroot (`--print-uris` listou o fecho
  exato); só o download dentro do chroot não funcionou.
- O `--config` do Niri foi conferido na documentação (wiki), não
  contra o binário do Niri 26.x do alvo: se o flag mudar de
  comportamento nessa versão, o lançador falha com a mensagem
  de config ausente/erro do Niri — e o fallback é o config do
  usuário (`~/.config/niri/config.kdl`).
- Sem ícone de sessão (`assets/` vazio): o `polvo.desktop` não
  referencia ícone; o greeter mostra só o nome.

## Limite honesto da Fase 10

Provado aqui (lógica + testes sem GPU/sessão + compilação/
linkagem + binário real):

- Modelo de estado puro: outputs (modo/escala/primária),
  janelas (foco único, `defocus`), workspaces (política
  documentada: dinâmicos por saída, poda de vazios),
  entrada (modificadores, clamp do ponteiro), superfícies
  (toplevel/layer/popup/subsurface), sessão (logind) e
  XWayland (máquina de estado, detecção do binário, comando
  base com os args conferidos no Smithay 0.7.0) — 33 testes no
  `polvo-compositor`, todos sem hardware.
- Backend Smithay compilado e linkado (stable 1.100.1 e Rust
  1.85.1): DRM (`drm` 0.14.1), GBM (`gbm` 0.18.0, com
  `libgbm.so` no sysroot), EGL + GlesRenderer, libinput,
  libseat, udev, wayland-server 0.31.14 — o `cargo build`
  prova a API e a linkagem, não o hardware.
- `polvo-compositor --probe` real neste host (nas duas
  toolchains, saídas idênticas): DRM/GBM/EGL indisponíveis
  (sem `/dev/dri`), sessão libseat criada, udev com 0 GPUs,
  libinput criado. O binário sem argumento falha limpo (exit 1).
- Migração do shell: trait `WindowManager` + `NiriClient`
  (comportamento idêntico — os testes das Fases 4/8 passam sem
  mudança de expectativa) + `LocalWindowManager` aplicando as
  5 ações sobre o modelo próprio + teste com gerenciador falso
  provando o roteamento no `Shell`. O shell continua sobre o
  Niri por default.
- Correção de um teste intermitente pré-existente (dois
  `ENV_LOCK` separados no `shell_run.rs`): 10/10 rodadas do
  `polvo-shell` passam após a correção.

**Não provado aqui (só no alvo):**

- Nenhum quadro do compositor próprio foi desenhado ou
  apresentado: sem GPU, sessão Wayland ou Niri neste host, o
  `probe_drm` nunca viu um conector real, o `GbmAllocator`
  nunca alocou um buffer, o `EGLDisplay`/`GlesRenderer` nunca
  inicializaram e nenhum modo real foi lido de um EDID. A
  sonda DRM, o GBM e o EGL só serão provados na ISO do Polvo
  OS / hardware real (o alvo tem Ironlake, OpenGL 2.1 — o
  GLES2 do Smithay é o teto, como no renderer da Fase 3).
- Nenhum display Wayland servidor rodou: sem
  `wayland-server::Display`, não há xdg-shell/layer-shell do
  lado servidor, nenhum cliente conectou e nenhuma superfície
  foi mapeada de verdade. As superfícies da Fase 10 são
  estado, não protocolo ativo.
- Nenhum evento real de entrada chegou: o modelo de entrada
  foi alimentado só por testes; libinput com teclado/mouse
  reais, o `LibinputInputBackend` no loop e o keymap via
  xkbcommon só serão provados no alvo.
- Nenhuma sessão real foi adquirida: a abertura do libseat
  OK aqui NÃO prova seat concedido/ativo — a ativação vem
  pelo evento `Enable`, só com seat real e logind. O
  `CompositorSession::current()` falha limpo aqui (sem
  barramento do sistema); `Lock()`/`Unlock()` do logind
  continuam pendentes de prova no alvo (como na Fase 6).
- Nenhuma janela X11 passou pelo compositor: o XWayland é
  plano + máquina de estado + comando base. O `spawn` real,
  o `XwmHandler` e a ponte de clipboard X11↔Wayland dependem
  do loop de eventos (Fase 11) e do pacote `xwayland` no alvo
  (a confirmar no índice do trixie).
- O shell NUNCA rodou sobre o `LocalWindowManager` numa
  sessão: o adaptador é provado por testes (ações + eventos),
  não por uma sessão gráfica. A troca de backend no ponto de
  construção do `Shell` é o próximo passo de integração,
  depois do loop de eventos.
- O `polvo-settings logout` continua dirigido ao Niri
  (ADR 0019): sem sessão com o compositor próprio, não há
  como provar o logout por ele.

## Limite honesto da Fase 11

Provado aqui (lógica + testes com cliente in-process +
compilação/linkagem + binário real):

- Loop de eventos com calloop (timers oneshot/periódico,
  `LoopSignal`, SIGINT/SIGTERM parando o `run`) — 5 testes
  no `event_loop.rs`, incluindo o teste de SIGTERM (que
  travou o `cargo test` na primeira versão: `raise` numa
  thread externa manda o sinal para a thread errada e o
  signalfd nunca o vê; o disparo agora é por timer dentro
  do próprio loop, com timer de segurança de 2 s que falha
  o teste em vez de travar).
- Display servidor de verdade: cliente in-process
  (`wayland-client` + `UnixStream::pair`) conecta, vê os 6
  globais, abre toplevel (janela no modelo com app_id/título
  + superfície mapeada com o tamanho do buffer shm),
  abre layer surface (camada Top, namespace "panel", mapeada
  1920x32) e destruir o toplevel remove janela e superfície
  do modelo — 4 testes no `server.rs`.
- `DrmCompositor` por saída: máquina de estados
  (`Unavailable`/`Pending`/`Active`), dano com teto de 32
  retângulos, `create_drm_compositor` com o caminho completo
  (DRM → GBM → EGL → GLES) compilado e linkado; sem GPU, a
  criação falha limpo (3 testes de estado).
- libinput no loop: tradução teclado/movimento
  relativo/absoluto/botão/eixo para os eventos internos
  modelados na Fase 10, com backend falso (6 testes);
  `insert_libinput_source` genérico sobre o dado do loop.
- XWayland: feature habilitada com o pin `encoding_rs
  =0.8.35` (ver ADR 0021); spawn falha limpo sem binário;
  máquina de estados só avança para `Ready` de `Starting`
  com o mesmo display.
- Sessão local de ponta a ponta sem GPU: cliente abre
  toplevel no servidor, o shell (sobre o
  `LocalWindowManager` do mesmo modelo) vê a janela após o
  tick do loop e o `close_window` do shell tira a janela do
  modelo e do shell — teste de integração no
  `local_session.rs`. No caminho, um bug real: `rename_window`
  mudava o modelo sem emitir evento, então o shell via a
  janela sem app_id/título (corrigido + teste de regressão).
- `polvo-compositor --local-session` real neste host: sobe
  (socket ausente sem `XDG_RUNTIME_DIR`, libinput no loop,
  XWayland indisponível, shell sobre `polvo-compositor`) e
  sai 0 no SIGTERM. `--probe` idêntico ao da Fase 10.

**Não provado aqui (só no alvo):**

- Nenhum quadro real foi apresentado: `present_empty_frame`
  só limpa a tela (sem elementos de superfície); o
  `DrmDeviceNotifier`/vblank não é ligado ao loop; o dano
  final por quadro é do `OutputDamageTracker` interno do
  Smithay. Quadros com superfícies, vsync e dano parcial só
  serão provados com GPU real (o alvo tem Ironlake, OpenGL
  2.1 — o GLES2 do Smithay é o teto).
- Nenhum evento libinput real chegou: a tradução é provada
  com backend falso; teclado/ponteiro reais, o keymap via
  xkbcommon e o notifier da sessão libseat (pausa/retoma do
  seat) só serão provados no alvo. O seat anuncia
  teclado+ponteiro, mas as teclas/ponteiro NÃO são enviados
  aos clientes focados nesta fase.
- Nenhuma janela X11 real foi mapeada: sem o binário
  `Xwayland` neste host (nem no `PATH`), o spawn falha limpo;
  geometria de janelas X11 não é modelada, mover/redimensionar
  interativo é no-op e o clipboard X11↔Wayland não existe.
  Falta o pacote `xwayland` no Trixie (ver ADR 0021).
- Nenhuma janela real foi vista por um cliente gráfico: os
  clientes dos testes são in-process; um app real (ex.:
  `foot`, Thunar) conectando no socket da sessão local,
  com `wl_output` e `configure` reais, só será provado no
  alvo. Grab de popup não é honrado; `reposition_request`
  só confirma a posição atual; buffers dmabuf não mapeiam
  tamanho (só no caminho do renderer).
- A sessão local roda sem saída gráfica: sem GPU, não há
  `DrmCompositor` ativo nem quadro apresentado. O login
  gráfico no compositor próprio (sessão no LightDM) é o
  próximo passo de integração, depois da prova no alvo.

## Limite honesto da Fase 12

Provado aqui (lógica + testes com clientes in-process +
compilação/linkagem + binário real + `.deb` montado):

- Quadros com elementos reais: `present_frame` só apresenta
  com dano acumulado e consome o dano (`FrameDamage::take`);
  `render_plan` ordena por camada (Background < Bottom <
  toplevel < Top < popup < Overlay) com hit-test respeitando
  o empilhamento; `on_vblank` marca `Presented` só se o
  quadro estava `Queued`; `create_drm_compositor` devolve o
  `DrmDeviceNotifier` e o CRTC (antes descartados) e o loop
  os insere como fonte. `force_full_damage` marca dano total
  de verdade (bug achado nos testes: antes só adicionava um
  retângulo gigante, que o `add()` não vira em dano total —
  corrigido com `FrameDamage::mark_full()`).
- Teclado e ponteiro aos clientes focados: tecla evdev 30
  chega ao cliente como 30 (pressionar/soltar), enter +
  motion do ponteiro, botão 274 e eixo vertical; o foco de
  teclado segue o foco do modelo (leave + enter ao trocar);
  `sync_focus` só reenvia motion quando a superfície sob o
  cursor muda. Dois detalhes do Smithay encontrados nos
  testes e documentados nas ADRs: o fio Wayland carrega o
  código evdev (o `Keycode` do Smithay é xkb, evdev + 8) e o
  primeiro motion sobre uma superfície nova só gera `enter`.
- Grab de popup honrado: o grab foca o popup (o compositor
  precisa focá-lo explicitamente — o `PopupKeyboardGrab`
  ignora `set_focus` enquanto ativo), a tecla chega ao popup
  e o clique fora (de outro cliente) dispensa o popup
  (`popup_done`) e o foco volta ao toplevel.
- `wl_data_device`: seleção `text/plain` do cliente A chega
  ao cliente B focado (oferta + evento `selection`) e B lê
  `"ola"` escrito por A — volta completa provada in-process.
- Notificador libseat no loop: pausar suspende
  `present_frames` (0) e retomar força dano total; a troca
  é idempotente (sem evento duplicado).
- Geometria X11: `CompositorWindow` com geometria, `open_window`
  com tela cheia da saída, `X11MoveResizeGrab` (mover/
  redimensionar com o ponteiro, tamanho mínimo 1 px) — 4
  testes puros; `configure_request`/`configure_notify`
  atualizam o modelo.
- Sessão no LightDM preparada: `polvo-compositor.desktop`
  + `polvo-compositor-session` no `.deb` (verificado com
  `dpkg-deb -c`); o `Depends` ganhou `libgbm1`, `libseat1`,
  `libudev1`, `libinput10`, `libwayland-server0` (DT_NEEDED
  diretos do binário, nomes conferidos no trixie) e o
  `Recommends` ganhou `xwayland` (2:24.1.6-1 no trixie).
- Infra do host restaurada durante a fase (sem instalar nada
  no sistema): o `.sysroot` tinha os links `.so` sem as
  libs versionadas (`libinput.so.10`, `libseat.so.1` — os
  runtime libs apt tinham sumido num restart); os `.deb`
  runtime foram baixados (`apt-get download`) e extraídos
  para o sysroot (`libinput10`, `libseat1`, `libmtdev1t64`,
  `libevdev2`, `libwacom9`, `libgudev-1.0-0`).

**Não provado aqui (só no alvo):**

- Nenhum quadro real foi apresentado: `present_frame`,
  `render_elements` e `on_vblank` são caminho de código
  testado em estado (máquina de quadros, dano, plano de
  render) — sem GPU, nenhum `DrmCompositor` ficou ativo e
  nenhum vsync chegou de verdade. Quadros com superfícies,
  vsync e dano parcial só serão provados com GPU real (o
  alvo tem Ironlake, OpenGL 2.1 — o GLES2 do Smithay é o
  teto).
- Nenhum evento libinput real chegou: o libinput no loop
  despacha sem dispositivos; o caminho libinput → modelo →
  cliente é o mesmo código, mas teclado/ponteiro reais, o
  keymap via xkbcommon e a pausa/retoma do seat só serão
  provados no alvo.
- Nenhum aplicativo real usou o clipboard/DnD: a prova foi
  entre dois clientes de teste in-process; colar/arrastar
  num app real (ex.: Firefox), DnD iniciado pelo servidor
  (grade/dock → cliente) e a ponte X11 ↔ Wayland ficam
  para a próxima fase (ver ADRs 0022–0023).
- Nenhuma janela X11 real foi mapeada: sem o binário
  `Xwayland` neste host, o spawn falha limpo; o `X11Wm`, o
  grab de mover/redimensionar e a geometria só serão
  provados no alvo (com o pacote `xwayland` instalado).
- Nenhuma sessão gráfica real no compositor próprio: a
  sessão aparece no seletor do LightDM (arquivos no `.deb`),
  mas nunca foi aberta — o login, o quadro real e a volta
  para a sessão Niri só serão provados no alvo.
- Nenhuma janela real foi vista por um cliente gráfico: os
  clientes dos testes continuam in-process; um app real
  (ex.: `foot`, Thunar) conectando no socket da sessão
  local, com `wl_output` e `configure` reais, só será
  provado no alvo. Buffers dmabuf continuam sem mapear
  tamanho (só no caminho do renderer).

## Limite honesto da Fase 13

Provado no alvo (VM QEMU, ISO #82, `virtio-gpu-pci`, sem
rebuild da ISO — rota e evidência em
`docs/evidence/fase13/`, ADR 0024):

- Sessão local sobe e sai limpa: `polvo-compositor
  --local-session` (lightdm parado) sobe com socket
  `wayland-1`, libinput no loop, notificador libseat no loop,
  1 compositor de saída DRM, XWayland `:0` lançado e shell
  sobre o compositor próprio; sai limpa no SIGTERM do
  `system_powerdown` (3 ciclos reproduzidos, `f13-comp.log`
  com "sessão encerrada" em todos). Loop saudável: thread
  principal em `do_epoll_wait` (ocasionalmente R), demais
  em `futex_wait_queue`/`do_sys_poll`, VmRSS ~118–130 MB,
  9–10 threads, sem erro no dmesg.
- Probe real com GPU virtual: `drm: disponível (1 saída(s)
  em /dev/dri/card0)`, `gbm: disponível`, `egl: disponível
  (display+renderer em /dev/dri/card0)`, `sessão:
  disponível`, `udev: disponível (1 GPU(s) no seat seat0)`,
  `libinput: disponível`. Todas as dependências novas do
  `.deb` já estavam na ISO (libgbm1 25.0.7-2, libseat1
  0.9.1-1, libinput10 1.28.1-1, libudev1 257.13-1,
  libwayland-server0 1.23.1-3, xwayland 2:24.1.6-1) — nenhum
  `.deb` extra foi necessário.
- CRTC habilitado: `/sys/class/drm/card0-Virtual-1/status:
  connected`, `enabled: enabled` em todos os snapshots, do
  primeiro (antes de qualquer cliente) ao último — CORREÇÃO
  (Fase 14, ADR 0027): isto é o fbcon (console), NÃO o nosso
  modeset. O "compositores de saída (DRM): 1" da Fase 13
  contava também os que falharam em `try_create` (sem
  logger, a falha era invisível). **A Fase 13 nunca provou
  DRM master/modeset.**
- Clientes Wayland reais conectam: `foot` (2 instâncias em
  ciclos distintos) conecta, enumera os globais do
  compositor e recebe o `configure` inicial; fica vivo por
  4+ minutos com o compositor segurando o fd do cliente
  (fds 35 → 43+). O log do foot lista os protocolos
  ausentes (primary selection, XDG activation, fractional
  scaling, server-side cursors, toplevel icon, text input,
  decoration manager) — lacunas reais, não erros.
- Janela X11 real roda: Firefox ESR sob XWayland `:0`
  (`GDK_BACKEND=x11 DISPLAY=:0 firefox-esr --no-remote
  about:blank`) sobe com processo principal + content
  processes (socket, tab, rdd, forkserver) e fica vivo;
  reproduzido em 2 ciclos. O compositor aceita a conexão
  do XWayland (fds 35 → 43 quando o Firefox sobe).
  Observação: o Firefox tenta o backend Wayland primeiro e
  cai para o X11 ("Failed to open Wayland display, fallback
  to X11") — o backend Wayland dele não inicia contra este
  compositor (causa não investigada).
- `wl-copy` completa o roundtrip de `set_selection` (rc=0
  com `timeout 15`, sem travar — o deadlock dos ciclos 3–4
  era bug do harness: o daemon do wl-copy segurava o pipe
  do `tee`; corrigido com redireção para arquivo).
- Host: `cargo build/test/clippy/fmt` nas duas toolchains
  (1.100.1 e 1.85.1) — 347 testes, 0 falhados, clippy e fmt
  limpos (ver "Evidência de build/test (Fase 13)").

**Não provado (só no alvo real / com instrumentação):**

- Nenhum quadro com conteúdo foi visto: o screendump do
  QEMU congela no último quadro do fbcon quando o
  compositor assume o DRM (md5 idêntico entre capturas) —
  é limite de observabilidade do harness, não prova de
  ausência de quadro. CORREÇÃO (Fase 14, ADR 0027): o CRTC
  habilitado NÃO prova o modeset (é o fbcon); sem contador
  de quadros nem logger no servidor, não dava para afirmar
  que `present_frame` rodou — e a Fase 14 provou que ele
  NÃO rodava (o `DrmCompositor` nunca foi criado: sem DRM
  master). Falta: logger no compositor (env_logger) ou
  captura via VNC/RFB do scanout.
- Nenhuma tecla chegou a um cliente: 3 testes cegos
  (`echo ... > /mnt/f13-key.txt` digitado por sendkey com
  o foot supostamente focado) não produziram o arquivo —
  as teclas não chegaram a nenhum shell. Não dá para
  distinguir "foot nunca mapeou (sem foco)" de "tecla não
  chega ao libinput" com a evidência atual. A entrega de
  tecla a cliente focado continua provada só in-process
  (Fase 12).
- Clipboard Wayland ↔ Wayland entre apps reais NÃO
  provado: `wl-paste` nunca recebeu a seleção (rc=124,
  timeout de 15 s, conteúdo vazio). Causa identificada no
  código: o Smithay 0.7 nega `set_selection` de cliente
  sem foco de teclado (`client_of_object_has_focus`) e só
  oferece a seleção ao cliente com foco de data-device
  (`set_data_device_focus` a partir do foco de teclado) —
  `wl-copy`/`wl-paste` são clientes sem superfície e sem
  foco, então a seleção é negada em silêncio (o wl-copy
  sai 0 porque o roundtrip completa) e o paste fica sem
  oferta. É o modelo de segurança do protocolo, não um
  bug do compositor; a volta completa continua provada
  só in-process entre clientes focados com toplevel
  (teste `clipboard_selection_reaches_focused_client_and_
  reads_back`). Falta: teste de clipboard entre clientes
  focados reais (ex.: copiar no foot focado e colar no
  segundo foot focado).
- DnD iniciado pelo servidor: não testado (nenhum gesto
  de arrastar foi exercido; o grab de DnD do servidor
  continua provado só in-process, Fase 12).
- Ponte X11 ↔ Wayland (seleção/clipboard entre os dois
  mundos): não testada — o Firefox rodou via X11, mas
  nenhuma seleção cruzou a ponte.
- Login gráfico no compositor próprio: não provado — a
  sessão foi rodada via TTY com o lightdm parado, não
  pelo seletor do LightDM; o `.desktop` continua só
  preparado (ADR 0023).
- Dmabuf: nenhum buffer dmabuf foi apresentado (o foot
  usa shm); vsync real e dano parcial na tela continuam
  sem medida.
- O que o virtio-gpu prova vs o hardware real (i3
  Ironlake, OpenGL 2.1): o caminho DRM/KMS + GBM + EGL
  (llvmpipe no guest, sem aceleração) e o loop do
  compositor estão provados; desempenho real, sessão
  longa real e o driver Ironlake de verdade continuam só
  no hardware do usuário.

Achados laterais (não são da Fase 13, registrar sem
resolver aqui): `polvo-shell` NÃO roda sob o Niri na VM
(`pgrep -a polvo-shell` vazio em 2 boots, Niri subindo
por autologin, tty1 preto) — pendência para as Fases
2–4. Dois bugs de harness achados e corrigidos durante a
fase: `SUDO="echo live | sudo -S"` em variável não cria
pipe (a instalação falhava em silêncio); logs do FAT em
append faziam o autotest ler o socket do ciclo anterior
(`WAYLAND_DISPLAY` com `\n` duplicado — nenhum cliente
Wayland conectava no ciclo 5).

## Limite honesto da Fase 4

Provado aqui (lógica + testes sem sessão + compilação/linkagem):

- Modelos, cenas, hit-test, navegação por teclado, busca,
  parsing de `.desktop`, estados de janelas/workspaces e IPC
  (parse/serialização/reconexão) — tudo com testes.
- `polvo-runner --list` e lançamento real (`/bin/true` e
  LibreOffice neste host).
- `polvo-shell` recusa sem Wayland e falha limpo com display
  inexistente.
- `present_shm` compila e linka; `GlesRenderer::new_from_wayland`
  compila e linka com os ponteiros brutos.

**Não provado aqui (só no alvo):**

- Nenhuma superfície layer-shell foi criada: sem sessão Wayland
  e sem Niri neste host, `Client::connect()` falha e o `run()`
  nunca passou da guarda. Painel, dock e overlays desenhados só
  serão provados na ISO do Polvo OS / hardware com Niri.
- Nenhum evento real do Niri foi recebido: o stream, a
  reconexão e as ações (`FocusWindow`, `CloseWindow`, etc.) só
  foram testados contra JSON gravado. A versão do protocolo foi
  conferida contra o `niri-ipc` 25.2.0; o Niri do Polvo OS é
  26.04+1.2 e o crate avisa que não é API-estável — reconferir
  na prova no alvo.
- `present_shm` nunca anexou um buffer de verdade (sem
  compositor); o rastreio de `release` só foi testado na
  máquina de estado.
- O relógio usa o TZif do host; no alvo, `/etc/localtime` precisa
  existir (Debian o tem por padrão).
- Ícones SVG não são decodificados (fallback de inicial); ícones
  PNG foram provados decodificando o do LibreOffice aqui.

## Limite honesto da Fase 3

Provado aqui (software + testes unitários + compilação/linkagem
GLES2):

- Backend por software desenha tudo (formas, gradientes,
  bordas, sombras, imagens, texto) com pixels verificados.
- Texto real medido e desenhado (DejaVu presente neste host).
- GLES2 compila, linka e falha limpo sem GPU
  (`GlesRenderer::new` → `Error::Renderer` citando EGL).
- Batch, atlas e shaders testados sem GPU.

**Não provado aqui (só no alvo):**

- Nenhum quadro GLES foi desenhado/apresentado: sem GPU
  (`/dev/dri` inexistente), sem sessão Wayland e sem Niri neste
  host. Shaders não foram compilados por um driver real; atlas,
  texturas, vsync, dano parcial e `new_from_wayland` só serão
  provados na ISO do Polvo OS / hardware com GPU.
- A origem dos retângulos de dano (`eglSwapBuffersWithDamageKHR`,
  `y` invertido) é convenção GL — verificar no alvo.
- A grade em software não chega a 60 fps (27,9 ms ≈ 36 fps
  neste host); no alvo (i3 1ª geração) será mais lento — o GLES
  é o caminho principal, o software é fallback.

## Em desenvolvimento

- Fase 9: aguardando prova no alvo (ISO do Polvo OS / hardware
  real): login gráfico selecionando "Polvo Desktop" no LightDM,
  Niri real com o `niri-polvo.kdl`, `polvo-shell` subindo por
  `spawn-at-startup` com painel/dock visíveis, e volta para a
  sessão Niri. O `.deb` instala e roda no chroot Debian 13, mas
  a sessão gráfica em si não foi provada aqui.
- Fase 8: aguardando prova no alvo (ISO do Polvo OS / máquina
  com GPU + sessão Wayland + Niri): quadros GLES no compositor,
  latência tecla→quadro, tempo de abertura da grade, CPU em
  repouso na sessão real, sessão longa com serviços reais, e o
  comportamento do cache de sombra com muitas janelas de
  tamanhos distintos no overview.
- Fase 6: aguardando prova no alvo (ISO do Polvo OS / máquina
  com GPU + sessão Wayland + Niri + serviços reais): toggles
  executando de verdade, notificações de apps reais, lock/
  unlock com logind real, brilho em backlight real.
- Fase 7: aguardando prova no alvo (ISO do Polvo OS / máquina
  com GPU + sessão Wayland + Niri, 2 monitores): escala
  fracionária real (1.5x), painel em 2x, escalas diferentes por
  saída, troca de saída em tempo de execução, apps GTK/Flatpak/
  X11 na grade e no lançamento, suspender/retomar.
- Fase 4: aguardando prova do shell no alvo (ISO do Polvo OS /
  máquina com GPU + sessão Wayland + Niri): painel visível,
  dock, overview/grade abrindo, eventos do Niri chegando.
- Fase 3: aguardando prova de desenho GLES real no alvo (ISO do
  Polvo OS / máquina com GPU + sessão Wayland + Niri).
- Fase 2: aguardando prova de superfície real no alvo.

## Pendente

- Fase 2 (resto): provar `Client::connect` + `create_layer_surface`
  no Niri real (painel de teste) e registrar o resultado.
- Fase 3 (resto): provar `GlesRenderer` desenhando numa
  superfície Wayland real (painel de teste com cena da Fase 3:
  fundo, texto, cantos arredondados, sombra) e registrar saídas,
  `configure` e fechamento.
- Fase 4 (resto): provar o shell no alvo — `polvo-shell` subindo
  na sessão Niri, painel/dock visíveis, overview/grade abrindo,
  IPC recebendo janelas/workspaces reais, foco/fechar/mover
  funcionando, `present_shm` e GLES apresentando quadros.
  Reconferir o protocolo IPC contra o Niri 26.x do alvo.
- Fase 5 (resto): provar no alvo — NM (estado, redes, conexão
  Wi-Fi), BlueZ (dispositivos, parear), PipeWire (volume/mudo
  no sink real), UPower (bateria, perfil), Polkit (ação
  privilegiada pedindo autenticação), teclas ABNT2 na sessão
  real (incl. `ç` e acentos), ícones SVG na grade, loop por
  poll recebendo eventos Wayland reais.
- Fase 6 (resto): provar no alvo — toggles (Wi-Fi liga/desliga
  no NM real, Bluetooth, volume/mudo no sink real, perfil de
  energia, brilho num backlight real), notificações de apps
  reais (e a decisão mako vs servidor próprio), lock/unlock
  com logind real (tela abrindo e desbloqueando via agente do
  sistema), `polvo-settings` na sessão real, reload ao vivo
  da config.
- Fase 7 (resto): provar no alvo — escala fracionária real
  (1.5x), painel em 2x, 2 monitores com escalas diferentes,
  troca de saída em tempo de execução, apps GTK e Flatpak na
  grade, janelas X11 via xwayland-satellite, suspender/retomar.
  Implementar área de transferência e DnD (`wl_data_device`)
  antes de prová-los.
- Fase 8 (resto): provar no alvo — quadros GLES no compositor
  (fps/vsync), latência tecla→quadro, tempo de abertura da
  grade, CPU em repouso na sessão real, sessão longa com
  serviços reais, cache de sombra com muitas janelas de
  tamanhos distintos no overview.
- Fase 9 (resto): provar no alvo — login gráfico selecionando
  "Polvo Desktop" no LightDM, Niri real com o `niri-polvo.kdl`
  (reconferir o flag `--config` contra o Niri 26.x do alvo),
  `polvo-shell` subindo por `spawn-at-startup`, painel/dock
  visíveis, volta para a sessão Niri; e executar o `debian/rules`
  via `debuild` quando houver o toolchain.
- Fase 10 — Compositor próprio (Smithay): base CONCLUÍDA com
  limite honesto (ver "Limite honesto da Fase 10"); falta provar
  no alvo — sonda DRM com conector real, GBM/EGL com GPU.
- Fase 11 — Compositor próprio (Smithay): loop, display
  servidor, `DrmCompositor` por saída, libinput no loop,
  XWayland e shell sobre o `LocalWindowManager` CONCLUÍDOS
  com limite honesto (ver "Limite honesto da Fase 11");
  falta provar no alvo — quadros reais com GPU, entrada
  real, janelas X11 reais e sessão gráfica no LightDM.
- Fase 12 — Compositor próprio (Smithay): quadros com
  elementos reais e dano real, teclado/ponteiro aos clientes
  focados, grab de popup e `wl_data_device`, notificador
  libseat no loop, geometria X11 com grab de mover/
  redimensionar e sessão no LightDM preparada CONCLUÍDOS
  com limite honesto (ver "Limite honesto da Fase 12" e
  ADRs 0022–0023); prova no alvo feita na Fase 13 (ver
  "Limite honesto da Fase 13" e ADR 0024).
- Fase 13 — Prova no alvo (VM QEMU/virtio-gpu, ISO #82)
  CONCLUÍDA com limite honesto (ver "Limite honesto da
  Fase 13" e ADR 0024); falta provar — quadro com conteúdo
  visto (logger no compositor ou captura VNC do scanout),
  tecla chegando a cliente focado real, clipboard entre
  clientes focados reais, DnD iniciado pelo servidor, ponte
  X11 ↔ Wayland, login gráfico na sessão do compositor
  próprio, e tudo isso no hardware real do usuário
  (Ironlake) — não só na VM.

## Erros conhecidos

1. **Não testado — superfície real (Fases 2, 3 e 4).** Sem GPU
   (`/dev/dri` inexistente), sem sessão Wayland
   (`WAYLAND_DISPLAY` vazio) e sem Niri neste host.
   `Client::connect()` falha aqui com `Error::Wayland` (coberto
   por teste), `GlesRenderer::new()` falha com `Error::Renderer`
   (coberto por teste), `create_layer_surface()` / `draw()` GLES /
   `present_shm()` nunca foram executados contra um compositor e
   nenhum evento real do Niri foi recebido. Não afirmar que
   funciona no Niri até a prova no alvo.
2. Host (Ubuntu 24.04, kernel 7.0) ≠ alvo (Debian 13, kernel 6.12):
   o build de referência continua sendo no alvo ou em container
   Debian 13. Rust do rustup (1.100.1) é bem mais novo que o do
   Debian 13 (1.85.1); o workspace mantém MSRV 1.75 e edition
   2021 — e o build+teste+clippy com **1.85.1** passam
   (verificado nas Fases 3 e 4).
3. **Software lento com muitas sombras — MITIGADO na Fase 8:**
   a grade 1920x1080 com 24 sombras custava 27,9 ms/quadro
   neste host (box blur); com o cache de sprites de sombra
   (ADR 0015) caiu para 11,9 ms/quadro, 0 alocações/quadro.
   Resta o limite conhecido: com mais de 8 formas distintas de
   sombra por quadro, o LRU evicta e o custo volta ao do blur
   por quadro (27,3 ms no cenário variado, com churn de
   alocação). No alvo (i3) o software continua sendo fallback;
   o GLES é o caminho principal.
4. **Dev libs apagadas por restart do runtime (Fases 5–6):** o
   restart apagou `libpipewire-0.3-dev`, `libegl-dev`,
   `libgles-dev`, `libdrm-dev`, `libinput-dev`, `libseat-dev`,
   `wayland-protocols` e `libnm-dev` (instaladas na Fase 2).
   O replay do sistema (`os-intent replay`) rodava um
   `apt-get update` travado há 15+ min e as listas ficaram
   vazias, então o build do `polvo-system` foi feito com um
   sysroot local: .debs extraídos do cache do apt
   (`libpipewire-0.3-dev`, `libspa-0.2-dev`,
   `libpipewire-0.3-0t64`, `libspa-0.2-modules`) com
   `PKG_CONFIG_PATH` + `PKG_CONFIG_SYSROOT_DIR`, e libclang
   18 + libllvm18 baixados do arquivo Ubuntu (7,8 MB +
   27,5 MB, extraídos, não instalados) com `LIBCLANG_PATH`
   + `BINDGEN_EXTRA_CLANG_ARGS` (o `/usr/include/stdbool.h`
   sumiu com o restart; o gcc tem a cópia em
   `/usr/lib/gcc/x86_64-linux-gnu/13/include`). Nada foi
   instalado no sistema. **Mudança na Fase 6:** um segundo
   restart (2026-12-08, uptime 2 min ao retomar) apagou o
   sysroot provisório em `/tmp/pw-sysroot` e quase todas as
   dev libs de novo (restaram `ii` só `libwayland-dev` e
   `libxkbcommon-dev`; curiosamente, os arquivos `.pc` e os
   headers do PipeWire/SPA ainda existem em disco apesar do
   dpkg dizer que os pacotes não estão instalados). O sysroot
   foi **reconstruído num local durável, `./.sysroot/`**
   (171 MB — quase todo `libLLVM.so.1` 123 MB + `libclang`
   33 MB; podado do resto das extrações), com o helper
   **`build-env.sh`** (sourcar: `. ./build-env.sh` — exporta
   `PKG_CONFIG_PATH`, `PKG_CONFIG_SYSROOT_DIR`,
   `LD_LIBRARY_PATH`, `LIBCLANG_PATH` e
   `BINDGEN_EXTRA_CLANG_ARGS`) e `/.sysroot/` no `.gitignore`.
   Se o replay reinstalar as dev libs, o build volta a
   funcionar sem ele. No alvo (Debian 13) o build usa as dev
   libs do sistema normalmente — o sysroot é só limitação
   deste host.
5. **Restart do runtime na Fase 9 (2026-12-08 ~23:50 -03):**
   interrompeu a primeira tentativa do build 1.85.1 (sem log
   final; reexecutado do zero após o restart, OK) e apagou a
   lib runtime `libpipewire-0.3.so.0` do host (o `ldd` passou a
   dizer "not found" e os binários extraídos falhavam com exit
   127). O sysroot `./.sysroot/` sobreviveu (171 MB intactos).
   Os testes dos binários extraídos usaram a cópia do sysroot
   como stand-in da dependência (`LD_LIBRARY_PATH` apontando
   para `./.sysroot/usr/lib/x86_64-linux-gnu`) — o que é
   exatamente o que o `Depends: libpipewire-0.3-0t64` declara;
   no chroot Debian 13 a lib veio do trixie e tudo resolveu.
6. **apt dentro do chroot não fala com o proxy de egresso do
   sandbox (Fase 9):** `apt-get update`/`install` no chroot
   Debian 13 falha com "Connection failed [IP: <proxy de egresso do sandbox>]" (o proxy o proxy de egresso do sandbox), embora o TCP
   até o proxy funcione dentro do chroot (testado com
   `/dev/tcp`) e o `curl` funcione no host. A resolução das
   dependências foi provada pelo próprio apt do chroot
   (`--print-uris` listou o fecho exato, 38 pacotes); os
   `.deb`s foram baixados no host (curl) e instalados no chroot
   com `dpkg -i`. Limite do sandbox, não do pacote.

## Evidência de build/test (2026-12-08, Fase 3)

```text
$ ls /dev/dri
ls: cannot access '/dev/dri': No such file or directory
$ echo "WAYLAND_DISPLAY=[$WAYLAND_DISPLAY]"
WAYLAND_DISPLAY=[]

$ cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
72 passed; 0 failed
(polvo-renderer: 10, polvo-text: 6, polvo-renderer-software: 15,
 polvo-renderer-gles: 11, polvo-wayland: 12, demais: 18)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
72 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)

$ cargo run --release -p polvo-renderer-software --example bench
painel 1920x32                  0.271 ms/quadro  0 alocações/quadro
grade 1920x1080 (24 apps)      27.926 ms/quadro  0 alocações/quadro
grade sem sombras               8.277 ms/quadro  0 alocações/quadro
estresse 800x600 (20 janelas)  22.250 ms/quadro  0 alocações/quadro
texto 1920x1080 (50 rótulos)    0.717 ms/quadro  0 alocações/quadro
painel dano 100x32              0.017 ms/quadro  0 alocações/quadro
measure (cache quente)            2.52 µs/chamada
measure (cache frio, 1000 ún.)   85.50 µs/chamada
RSS: 3.048 KiB -> 31.540 KiB (4 framebuffers + fontes + caches)
```

Testes novos da Fase 3 (todos sem GPU): cores/gradiente/imagem/
animação/dano em `polvo-renderer`; medida/layout/cache/quebra em
`polvo-text`; cantos arredondados, blend (≤ 1 LSB), gradiente,
borda, sombra, imagem, texto, dano, resize e escala em
`polvo-renderer-software`; falha limpa sem GPU, ponteiros nulos,
`clip_quad`, batch, atlas e shaders ES2-only em
`polvo-renderer-gles`.

## Evidência de build/test (2026-12-08, Fase 4)

```text
$ cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
173 passed; 0 failed
(polvo-apps: 30, polvo-shell: 52, polvo-ipc: 13, polvo-wayland: 13,
 polvo-config: 8, polvo-system: 9, polvo-core: 3, polvo-renderer: 10,
 polvo-renderer-gles: 11, polvo-renderer-software: 15,
 polvo-session: 3, polvo-text: 6)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
173 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)

$ ./target/debug/polvo-shell
[ERROR polvo_shell] polvo-shell não iniciou: Wayland indisponível:
Polvo Desktop exige sessão Wayland; sessão atual: Unknown
(exit 1 — recusa correta sem sessão)
$ WAYLAND_DISPLAY=wayland-inexistente-polvo ./target/debug/polvo-shell
[ERROR polvo_shell] ... não foi possível conectar ao display
wayland-inexistente-polvo: Could not find wayland compositor
(exit 1 — falha limpa, sem pânico)
$ ./target/debug/polvo-runner --list
libreoffice-startcenter	LibreOffice
$ ./target/debug/polvo-runner --id inexistente-xyz
polvo-runner: app 'inexistente-xyz' não encontrado (exit 1)
$ ./target/debug/polvo-runner libreoffice
polvo-runner: lançado libreoffice-startcenter (exit 0)
```

Testes novos da Fase 4 (todos sem sessão): protocolo IPC real
(eventos, requisições, respostas, reconexão) em `polvo-ipc`;
favoritos + caminho + save/load em `polvo-config`; bateria/rede/
áudio com sysfs falso em `polvo-system`; parse de `.desktop`
reais (vim, libreoffice), catálogo, ícones PNG, busca e
lançamento em `polvo-apps`; TZif de São Paulo, keycodes evdev,
painel/dock/overview/grade, busca global e máquina de estado do
shell em `polvo-shell`; `present_shm` (falha sem superfície) e
rastreio de `release` em `polvo-wayland`.

## Evidência de build/test (2026-12-08, Fase 5)

```text
$ cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
220 passed; 0 failed
(polvo-shell: 57, polvo-system: 44, polvo-apps: 34,
 polvo-wayland: 16, polvo-ipc: 13, polvo-renderer: 10,
 polvo-renderer-gles: 11, polvo-renderer-software: 15,
 polvo-config: 8, polvo-core: 3, polvo-session: 3, polvo-text: 6)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
220 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
```

Build com sysroot local (ver "Erros conhecidos" 4):
`PKG_CONFIG_PATH=/tmp/pw-sysroot/usr/lib/x86_64-linux-gnu/pkgconfig
PKG_CONFIG_SYSROOT_DIR=/tmp/pw-sysroot
LD_LIBRARY_PATH=/tmp/pw-sysroot/usr/lib/x86_64-linux-gnu
LIBCLANG_PATH=/tmp/pw-sysroot/usr/lib/x86_64-linux-gnu/libclang-18.so.1
BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include
-I/usr/include -I/usr/include/x86_64-linux-gnu"`

Testes novos da Fase 5 (todos sem serviços reais): D-Bus com
barramento privado e mocks zbus (NM/BlueZ/UPower/Polkit) e
serviço ausente em `polvo-system`; pods Props
(parse/serialização, volume/mudo) e detecção de backend em
`polvo-system::audio`; keymap ABNT2 real (`ç`, `Ç`,
`´`+`a` → `á`) e US em `polvo-shell::keys`; SVG reais do host
em `polvo-apps::icons`; poll com pipe e watcher sem barramento
em `polvo-shell`; quick settings com "indisponível" e snapshots
indisponíveis sem serviços em `polvo-shell`.

## Evidência de build/test (2026-12-08, Fase 6)

```text
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
261 passed; 0 failed
(polvo-shell: 69, polvo-system: 62, polvo-apps: 34,
 polvo-wayland: 16, polvo-ipc: 13, polvo-renderer: 10,
 polvo-renderer-gles: 11, polvo-renderer-software: 15,
 polvo-config: 10, polvo-core: 3, polvo-session: 7,
 polvo-settings: 5, polvo-text: 6)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
261 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)

$ ./target/debug/polvo-settings
polvo-settings — configurações do Polvo Desktop
Uso: polvo-settings <comando> [args]   (exit 0)
$ ./target/debug/polvo-settings status
rede=indisponível bluetooth=indisponível áudio=indisponível
bateria=indisponível brilho=indisponível perfil=indisponível
(exit 0 — honesto, sem serviços neste host)
$ ./target/debug/polvo-settings wifi off
polvo-settings: sem barramento do sistema: D-Bus indisponível:
I/O error: No such file or directory (os error 2)   (exit 1)
$ XDG_CONFIG_HOME=/tmp/polvo-show-test ./target/debug/polvo-settings show
tema: dark / destaque: teal / animações: sim
altura do painel: 32px / tamanho do dock: 64px
segundos no relógio: não / favoritos: (nenhum)   (exit 0)
$ ./target/debug/polvo-shell
[ERROR polvo_shell] polvo-shell não iniciou: Wayland indisponível:
Polvo Desktop exige sessão Wayland; sessão atual: Unknown
(exit 1 — recusa correta sem sessão)
```

Env do build (ver "Erros conhecidos" 4): `. ./build-env.sh`
aponta `PKG_CONFIG_PATH`, `PKG_CONFIG_SYSROOT_DIR`,
`LD_LIBRARY_PATH`, `LIBCLANG_PATH` e
`BINDGEN_EXTRA_CLANG_ARGS` para `./.sysroot/`.

Testes novos da Fase 6 (todos sem serviços reais): toggles e
brilho com sysfs falso, `set_wireless_enabled` no mock NM em
`polvo-system`; servidor de notificações no barramento privado
e modelo do centro em `polvo-system::notifications`; logind
com mocks de Manager/Session no barramento privado em
`polvo-session::logind`; `Action::Quit` em `polvo-ipc`;
`show_seconds`/`dock_size`/`accent` em `polvo-config`;
`accent_color`/`from_config`, cenas e hit-tests de quick
settings e da central, ações do shell falhando limpo sem
serviços e reload de config em `polvo-shell`; CLI com HOME
temporário em `polvo-settings`.

## Evidência de build/test (2026-12-08, Fase 7)

```text
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
267 passed; 0 failed
(polvo-shell: 69, polvo-system: 62, polvo-apps: 34,
 polvo-wayland: 21, polvo-ipc: 13, polvo-renderer: 10,
 polvo-renderer-gles: 11, polvo-renderer-software: 16,
 polvo-config: 10, polvo-core: 3, polvo-session: 7,
 polvo-settings: 5, polvo-text: 6)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
267 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)

$ ./target/debug/polvo-runner --list
libreoffice-startcenter	LibreOffice   (exit 0)
$ ./target/debug/polvo-runner --id libreoffice-startcenter
polvo-runner: lançado libreoffice-startcenter   (exit 0)
$ ps -o pid,etime,stat,rss,cmd -p <soffice>
  PID ELAPSED STAT   RSS CMD
16858 00:09    Sl   94372 /usr/lib/libreoffice/program/soffice.bin
(soffice vivo ≥ 10 s sem DISPLAY/WAYLAND_DISPLAY; sem janela
verificável — não há sessão; processo encerrado após o teste)
$ ./target/debug/polvo-runner vim
polvo-runner: nada encontrado para 'vim'   (exit 1 — correto:
TryExec sem binário esconde o app)
$ ./target/debug/polvo-runner --id qemu
polvo-runner: app 'qemu' não encontrado   (exit 1 — NoDisplay)
$ ./target/debug/polvo-shell
[ERROR polvo_shell] polvo-shell não iniciou: Wayland indisponível:
Polvo Desktop exige sessão Wayland; sessão atual: Unknown
(exit 1 — recusa correta sem sessão)
$ ./target/debug/polvo-settings status
rede=indisponível bluetooth=indisponível áudio=indisponível
bateria=indisponível brilho=indisponível perfil=indisponível
(exit 0 — honesto, sem serviços neste host)
```

Testes novos da Fase 7 (todos sem sessão/compositor):
conversão 1/120 do `preferred_scale`, classificação dos novos
globais, saída primária = menor id de registry, ramos de
`pick_effective_scale` e fallback de `effective_scale` em
`polvo-wayland`; escala fracionária/sub-1.0 e `resize`
preservando a escala em `polvo-renderer-software`.

## Evidência de build/test (2026-12-08, Fase 8)

```text
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile [unoptimized + debuginfo] target(s) (0 warnings)
$ cargo test --workspace
273 passed; 0 failed
(polvo-shell: 70, polvo-system: 62, polvo-apps: 34,
 polvo-wayland: 21, polvo-ipc: 14, polvo-renderer: 10,
 polvo-renderer-gles: 11, polvo-renderer-software: 20,
 polvo-config: 10, polvo-core: 3, polvo-session: 7,
 polvo-settings: 5, polvo-text: 6)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 erros)   # Rust 1.85.1 = Debian 13
$ cargo +1.85.1 test --workspace
273 passed; 0 failed (27 suítes "test result: ok")
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)

$ cargo run --release -p polvo-renderer-software --example bench
painel 1920x32                  0.277 / 0.327 ms/quadro
grade 1920x1080 (24 apps)      11.897 / 12.118 ms/quadro  (Fase 3: 27,926)
grade sem sombras               9.307 / 9.213 ms/quadro
grade sombras variadas         27.657 / 27.324 ms/quadro  (24 alocações)
estresse 800x600 (20 janelas)   12.046 / 11.573 ms/quadro  (Fase 3: 22,250)
texto 1920x1080 (50 rótulos)    0.719 / 0.734 ms/quadro
painel dano 100x32              0.019 / 0.017 ms/quadro
sessão longa (1000 quadros)    12.016 / 11.951 ms/quadro, RSS delta 0 KiB
resize 100x                     1.517 / 1.017 ms/ciclo, RSS +1.844 KiB
(duas rodadas limpas, sem outra carga; 0 alocações/quadro exceto
sombras variadas)

$ cargo run --release -p polvo-shell --example long-session
repouso simulado (720 ticks, ~11,5 s): tick média 165,8 µs,
p95 253,2 µs, máx 2,4 ms; painel redesenhado 4x;
RSS 9.032 -> 10.236 KiB (delta 1.204 KiB)
grade aberta: 6,487 ms/quadro; overview: 5,888 ms/quadro
$ POLVO_LONG_SESSION_TICKS=3600 cargo run --release -p polvo-shell --example long-session
repouso simulado (3.600 ticks, ~57 s): tick média 187,2 µs,
p95 287,2 µs, máx 10,5 ms (tick de refresh de 5 s);
RSS 8.952 -> 10.144 KiB (delta 1.192 KiB — igual ao de 11,5 s:
estabiliza, não vaza)
```

Testes novos da Fase 8: cache de sombra (reuso, cor/offset fora
da chave, cap de 8, sprites grandes fora do cache) em
`polvo-renderer-software`; reconexão com servidor Niri falso em
socket Unix real em `polvo-ipc`; queda do IPC marcada no `tick`
do shell em `polvo-shell`. Números completos em
`docs/benchmarks/fase8.md` e decisões na ADR 0015.

## Evidência de build/test (2026-12-08, Fase 9)

```text
$ . ./build-env.sh && cargo build --release --locked
Finished `release` profile [optimized] target(s) in 11.05s (0 warnings)
$ cargo test --workspace
273 passed; 0 failed (27 suítes "test result: ok")
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
(saída vazia, exit 0)

$ cargo +1.85.1 build --release --locked
Finished `release` profile [optimized] target(s) in 2m 02s (0 erros)
$ cargo +1.85.1 test --workspace
273 passed; 0 failed
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo +1.85.1 fmt --check
(saída vazia, exit 0)

$ ldd target/release/polvo-shell
libwayland-client.so.0, libpipewire-0.3.so.0, libxkbcommon.so.0,
libgcc_s.so.1, libm.so.6, libc.so.6, libffi.so.8 (transitivo)
$ ldd target/release/polvo-settings
libpipewire-0.3.so.0, libgcc_s.so.1, libc.so.6
$ ldd target/release/polvo-runner
libgcc_s.so.1, libc.so.6
(sem libEGL/libGLES/libdrm/libdbus em nenhum binário — EGL é
dlopen, D-Bus é zbus puro Rust)

$ sh packaging/build/build-deb.sh
polvo-desktop_0.1.0-1_amd64.deb — 4.987.932 bytes
$ dpkg-deb --info .../polvo-desktop_0.1.0-1_amd64.deb
Package: polvo-desktop / Version: 0.1.0-1 / Architecture: amd64
Depends: libc6, libgcc-s1, libwayland-client0, libpipewire-0.3-0t64,
  libxkbcommon0, fonts-cantarell
Recommends: niri, dbus, libegl1, libgles2
Suggests: foot, swaybg, mako-notifier, network-manager-gnome, gnome-keyring
Installed-Size: 19977
$ dpkg-deb --contents ...
-rwxr-xr-x ./usr/bin/polvo-desktop-session (1603)
-rwxr-xr-x ./usr/bin/polvo-runner (705432)
-rwxr-xr-x ./usr/bin/polvo-settings (5399440)
-rwxr-xr-x ./usr/bin/polvo-shell (14335496)
-rw-r--r-- ./usr/share/polvo-desktop/config.toml.example (1276)
-rw-r--r-- ./usr/share/polvo-desktop/niri-polvo.kdl (7159)
-rw-r--r-- ./usr/share/wayland-sessions/polvo.desktop (238)
-rw-r--r-- ./usr/share/doc/polvo-desktop/{README.packaging.md,
  changelog.Debian, copyright}

$ dpkg-deb -x ... /tmp/polvo-deb-test   (10 arquivos, modos conferidos)
$ # lançador contra niri falso (namespace de mount privado)
STUB-NIRI args: --session --config /usr/share/polvo-desktop/niri-polvo.kdl
LAUNCHER_EXIT=0
$ /tmp/polvo-deb-test/usr/bin/polvo-desktop-session   (sem a config)
polvo-desktop-session: config do Polvo Desktop não encontrada:
  /usr/share/polvo-desktop/niri-polvo.kdl   (exit 1)
$ LD_LIBRARY_PATH=<sysroot> /tmp/polvo-deb-test/usr/bin/polvo-shell
[ERROR polvo_shell] polvo-shell não iniciou: Wayland indisponível:
  Polvo Desktop exige sessão Wayland; sessão atual: Unknown
  (exit 1 — recusa correta sem sessão)
$ LD_LIBRARY_PATH=<sysroot> /tmp/polvo-deb-test/usr/bin/polvo-settings status
rede=indisponível bluetooth=indisponível áudio=indisponível
bateria=indisponível brilho=indisponível perfil=indisponível
(exit 0 — honesto, sem serviços neste host)
$ XDG_CONFIG_HOME=/tmp/polvo-xdg-test .../polvo-settings show
tema: dark / destaque: teal / animações: sim
altura do painel: 32px / tamanho do dock: 64px
segundos no relógio: não / favoritos: (nenhum)   (exit 0 —
exemplo de config válido)
$ /tmp/polvo-deb-test/usr/bin/polvo-runner --list
libreoffice-startcenter	LibreOffice   (exit 0)
$ dpkg --root=/tmp/polvo-dpkg-root --dry-run -i ...deb
Selecting previously unselected package polvo-desktop.
Preparing to unpack ...   (DRYRUN_EXIT=0; não prova resolução
de dependências — ver o chroot abaixo)

$ debootstrap --variant=minbase trixie /tmp/polvo-trixie-root
I: Base system installed successfully.   (DEBOOTSTRAP_EXIT=0)
$ # apt do chroot resolveu o fecho (--print-uris, 38 pacotes, 14 MB):
$ # libpipewire-0.3-0t64_1.4.2-1, libwayland-client0_1.23.1-3,
$ # libxkbcommon0_1.7.0-2, xkb-data_2.42-1, fonts-cantarell_0.303.1-4,
$ # libspa-0.2-modules, libffi8, ... (download no host + dpkg -i
$ # no chroot — apt dentro do chroot não conecta no proxy; ver
$ # "Erros conhecidos" 6)
$ chroot /tmp/polvo-trixie-root dpkg -i /tmp/debs/*.deb /tmp/polvo-desktop_0.1.0-1_amd64.deb
Setting up polvo-desktop (0.1.0-1) ...   (DPKG_EXIT=0)
$ chroot ... dpkg -l polvo-desktop
ii  polvo-desktop  0.1.0-1  amd64  Polvo Desktop - ambiente gráfico independente (0.1)
$ chroot ... ldd /usr/bin/polvo-shell
todas as libs resolvidas em /lib/x86_64-linux-gnu/ (nenhum "not found")
$ chroot ... /usr/bin/polvo-shell
[ERROR polvo_shell] ... Wayland indisponível ... (exit 1)
$ chroot ... /usr/bin/polvo-settings status
rede=indisponível ... perfil=indisponível   (exit 0)
$ chroot ... /usr/bin/polvo-runner --list
(vazio — minbase sem .desktop; exit 0)
$ chroot ... PATH=/tmp/stubbin:$PATH /usr/bin/polvo-desktop-session
STUB-NIRI args: --session --config /usr/share/polvo-desktop/niri-polvo.kdl
(LAUNCHER_EXIT=0, com os caminhos reais instalados)
$ chroot ... dpkg -r polvo-desktop
Removing polvo-desktop (0.1.0-1) ...   (REMOVE_EXIT=0; todos os
arquivos removidos; reinstalação com exit 0, `ii` de novo)
```

Verificação de nomes no índice do Debian 13
(`packages.debian.org/trixie`, páginas lidas em 2026-12-08):
existem `libc6` (2.41-12+deb13u5), `libgcc-s1` (14.2.0-19),
`libwayland-client0`, `libxkbcommon0`, `libpipewire-0.3-0t64`
(1.4.2-1), `libegl1` (1.7.0-1+b2), `libgles2` (1.7.0-1+b2),
`fonts-cantarell` (0.303.1-4), `dbus` (1.16.2-2), `foot`
(1.21.0-2), `swaybg` (1.2.1-1), `mako-notifier` (1.10.0-1),
`network-manager-gnome` (1.36.0-3+b1), `gnome-keyring`; NÃO
existem `niri` nem `libpipewire-0.3-0` ("Package not available
in this suite"). `--config` do Niri conferido na wiki oficial
("Configuration: Introduction": "To use a different config file
path, pass it in the `--config` or `-c` argument to `niri`").

## Evidência de build/test (2026-12-09, Fase 10)

```
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile (0 warnings, stable 1.100.1)
$ cargo test --workspace
test result: ok. 308 passed; 0 failed (polvo-apps 34,
polvo-compositor 33, polvo-config 10, polvo-core 3,
polvo-ipc 15, polvo-renderer 10, polvo-renderer-gles 11,
polvo-renderer-software 20, polvo-session 7,
polvo-settings 5, polvo-shell 71, polvo-system 62,
polvo-text 6, polvo-wayland 21)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
OK, 0 diffs
$ cargo +1.85.1 build --workspace   (após o pin do calloop)
Finished `dev` profile (0 warnings)
$ cargo +1.85.1 test --workspace
test result: ok. 308 passed; 0 failed (idem)
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo +1.85.1 fmt --check
OK, 0 diffs

$ ./target/debug/polvo-compositor --probe
drm: indisponível (sem /dev/dri/card*)
gbm: indisponível (sem DRM)
egl: indisponível (sem DRM)
sessão: disponível (sessão libseat criada)
udev: disponível (0 GPU(s) no seat seat0)
libinput: disponível (contexto libinput criado)
(probe_exit=0; idem com o binário 1.85.1)
$ ./target/debug/polvo-compositor
polvo-compositor: não foi possível iniciar: compositor
indisponível: DRM indisponível (sem /dev/dri/card*)
(exit 1 — falha limpa sem GPU)
$ ./target/debug/polvo-compositor --version
polvo-compositor 0.1.0
$ ./target/debug/polvo-compositor --bad
polvo-compositor: argumento desconhecido: --bad (exit 2)
```

Versões conferidas no `.crate` do Smithay (2026-12-09):
0.7.0/0.6.0/0.5.1/0.4.4, todas edition 2021 e rust-version
1.80.1; `master` com MSRV 1.87 (commit de 2026-07-06).
`calloop` 0.14.4 = rust-version 1.71.1; 0.14.5 = 1.86.0
(por isso o pin). `libgbm-dev` 25.2.8-0ubuntu0.24.04.5
baixado do arquivo Ubuntu (HTTP 200) e extraído para
`./.sysroot` (nada instalado no sistema).
Teste intermitente do shell: 2 falhas em 17 rodadas antes da
correção do `ENV_LOCK`; 10/10 rodadas passam depois.

## Evidência de build/test (2026-12-09, Fase 11)

```
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile (0 warnings, stable 1.100.1)
$ cargo test --workspace
test result: ok. 332 passed; 0 failed (polvo-apps 34,
polvo-compositor 57, polvo-config 10, polvo-core 3,
polvo-ipc 15, polvo-renderer 10, polvo-renderer-gles 11,
polvo-renderer-software 20, polvo-session 7,
polvo-settings 5, polvo-shell 71, polvo-system 62,
polvo-text 6, polvo-wayland 21)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
OK, 0 diffs
$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 warnings)
$ cargo +1.85.1 test --workspace
test result: ok. 332 passed; 0 failed (idem)
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo +1.85.1 fmt --check
OK, 0 diffs

$ ./target/debug/polvo-compositor --probe
drm: indisponível (sem /dev/dri/card*)
gbm: indisponível (sem DRM)
egl: indisponível (sem DRM)
sessão: disponível (sessão libseat criada)
udev: disponível (0 GPU(s) no seat seat0)
libinput: disponível (contexto libinput criado)
(probe_exit=0; idem ao da Fase 10)
$ ./target/debug/polvo-compositor
polvo-compositor: não foi possível iniciar: compositor
indisponível: DRM indisponível (sem /dev/dri/card*)
(exit 1 — falha limpa sem GPU, idem à Fase 10)
$ timeout -s TERM --preserve-status 4 ./target/debug/polvo-compositor --local-session
polvo-compositor: sessão local (loop + display servidor)
polvo-compositor: sem socket (sem XDG_RUNTIME_DIR)
polvo-compositor: libinput no loop: true
polvo-compositor: XWayland indisponível (compositor indisponível: XWayland: Xwayland não encontrado no PATH)
polvo-compositor: shell sobre polvo-compositor
polvo-compositor: rodando (SIGINT/SIGTERM para sair)...
polvo-compositor: sessão encerrada
(exit 0 — o SIGTERM parou o loop e a sessão saiu limpa)
$ ./target/debug/polvo-compositor --version
polvo-compositor 0.1.0
$ ./target/debug/polvo-compositor --bad
polvo-compositor: argumento desconhecido: --bad (exit 2)
```

Mudanças de dependência (Fase 11): Smithay ganhou a feature
`xwayland` (ver ADR 0021); `calloop =0.14.4` com a feature
`signals` e `drm-fourcc 2.2` no `[workspace.dependencies]`;
`encoding_rs =0.8.35` pinado no `Cargo.lock` (a 0.8.44 é
edition 2024, rust-version 1.88 — quebraria o build 1.85.1).
Bug achado e corrigido na Fase 11: `rename_window`/
`set_window_floating` mudavam o modelo sem emitir evento
(o shell via a janela sem app_id/título) — agora emitem
`WindowOpenedOrChanged` + `WindowsChanged`, com teste de
regressão. Teste de SIGTERM corrigido (o `raise` numa thread
externa travava o `cargo test`; o disparo agora é por timer
dentro do próprio loop, com timer de segurança de 2 s).

## Evidência de build/test (2026-12-09, Fase 12)

```
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile (0 warnings, stable 1.100.1)
$ cargo test --workspace
test result: ok. 347 passed; 0 failed (polvo-apps 34,
polvo-compositor 72, polvo-config 10, polvo-core 3,
polvo-ipc 15, polvo-renderer 10, polvo-renderer-gles 11,
polvo-renderer-software 20, polvo-session 7,
polvo-settings 5, polvo-shell 71, polvo-system 62,
polvo-text 6, polvo-wayland 21)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
OK, 0 diffs
$ cargo +1.85.1 build --workspace
Finished `dev` profile (0 warnings)
$ cargo +1.85.1 test --workspace
test result: ok. 347 passed; 0 failed (idem)
$ cargo +1.85.1 clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo +1.85.1 fmt --check
OK, 0 diffs

$ ./target/debug/polvo-compositor --probe
drm: indisponível (sem /dev/dri/card*)
gbm: indisponível (sem DRM)
egl: indisponível (sem DRM)
sessão: disponível (sessão libseat criada)
udev: disponível (0 GPU(s) no seat seat0)
libinput: disponível (contexto libinput criado)
(probe_exit=0; idem ao das Fases 10–11)
$ ./target/debug/polvo-compositor
polvo-compositor: não foi possível iniciar: compositor
indisponível: DRM indisponível (sem /dev/dri/card*)
(exit 1 — falha limpa sem GPU, idem às Fases 10–11)
$ XDG_RUNTIME_DIR=/tmp timeout -s TERM --preserve-status 5 ./target/debug/polvo-compositor --local-session
polvo-compositor: sessão local (loop + display servidor)
polvo-compositor: socket wayland: wayland-1
polvo-compositor: libinput no loop: true
polvo-compositor: notificador libseat no loop: true
polvo-compositor: compositores de saída (DRM): 0
polvo-compositor: XWayland indisponível (compositor indisponível: XWayland: Xwayland não encontrado no PATH)
polvo-compositor: shell sobre polvo-compositor
polvo-compositor: rodando (SIGINT/SIGTERM para sair)...
polvo-compositor: sessão encerrada
(exit 0 — o SIGTERM parou o loop e a sessão saiu limpa)
$ ./target/debug/polvo-compositor --version
polvo-compositor 0.1.0
$ ./target/debug/polvo-compositor --bad
polvo-compositor: argumento desconhecido: --bad (exit 2)

$ cargo build --release --locked -p polvo-compositor
Finished `release` profile (4m 58s)
$ readelf -d target/release/polvo-compositor | grep NEEDED
libpipewire-0.3.so.0, libxkbcommon.so.0, libgbm.so.1,
libseat.so.1, libudev.so.1, libinput.so.10,
libwayland-server.so.0, libgcc_s.so.1, libc.so.6
$ sh packaging/build/build-deb.sh
polvo-desktop_0.1.0-1_amd64.deb (7.774.626 bytes)
$ dpkg-deb -c packaging/build/polvo-desktop_0.1.0-1_amd64.deb
./usr/bin/polvo-compositor (12.086.136 bytes)
./usr/bin/polvo-compositor-session
./usr/share/wayland-sessions/polvo-compositor.desktop
(+ os arquivos das Fases 9–11)
$ dpkg-deb -I packaging/build/polvo-desktop_0.1.0-1_amd64.deb
Installed-Size: 31781
Depends: libc6, libgcc-s1, libwayland-client0,
libpipewire-0.3-0t64, libxkbcommon0, libgbm1, libseat1,
libudev1, libinput10, libwayland-server0, fonts-cantarell
Recommends: niri, dbus, libegl1, libgles2, xwayland
```

Mudanças de dependência (Fase 12): nenhuma — pins mantidos
(`calloop =0.14.4`, `encoding_rs =0.8.35`, Smithay `=0.7.0`).
Bugs achados e corrigidos na Fase 12:
`force_full_damage` não marcava dano total (só adicionava um
retângulo gigante; o `add()` só vira total no teto de 32 —
corrigido com `FrameDamage::mark_full()`); `send_key`
passava o evdev direto como `Keycode` xkb (o fio carrega o
evdev; o `Keycode` do Smithay é evdev + 8 — corrigido com
`code + 8`); o grab de popup não focava o popup (o
`PopupKeyboardGrab` ignora `set_focus` enquanto ativo — o
compositor agora foca o popup explicitamente após o grab);
o teste de cliente abortava no `data_offer` (faltava o
`event_created_child` do `WlDataOffer`). Clippy: 3 erros
da Fase 11/12 corrigidos (`question_mark` em `surface_at`,
`if_same_then_else` duplicado no `layer_position` — os dois
ramos 0 eram o mesmo comportamento, colapsados). O `.sysroot`
perdeu as libs runtime apt num restart do runtime (links
`.so` quebrados: `libinput.so.10`, `libseat.so.1` ausentes);
restaurado com `apt-get download` + extração para o sysroot
(`libinput10`, `libseat1`, `libmtdev1t64`, `libevdev2`,
`libwacom9`, `libgudev-1.0-0`) — nada instalado no sistema.

## Evidência de build/test (2026-12-09, Fase 13)

Nenhum código mudou na Fase 13 (só prova); build/teste
repetidos no host para fechar a fase (log em
`docs/evidence/fase13/host-build.log`):

```
$ . ./build-env.sh && cargo build --workspace
Finished `dev` profile (0 warnings, stable 1.100.1)
$ cargo test --workspace
test result: ok. 347 passed; 0 failed (idem Fase 12)
$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile (0 erros)
$ cargo fmt --check
OK, 0 diffs
$ cargo +1.85.1 build/test/clippy/fmt --workspace
idem: 347 passed; 0 failed; clippy e fmt limpos
```

Prova no alvo (VM QEMU 8.2.2, `-m 2048 -smp 2 -vga none`,
OVMF, `-device virtio-gpu-pci`, ISO #82
`live-image-amd64.hybrid.iso`, 1.467.744.256 bytes, SHA256
8548de09…5b6e09; `.deb` novo 7.774.626 bytes transferido por
disco FAT `POLVO13` e instalado com `dpkg` no guest;
harness em `docs/evidence/fase13/` — `boot-vm.sh`,
`hmp.py`, `type.py`, `f13.sh`; logs por ciclo em
`fatlogs/`, `fatlogs3/`, `fatlogs4/`, `fatlogs5/`,
`fatlogs6/`; screendumps `shot-*.png`):

```
$ sh /tmp/f13.sh install   # guest, via TTY2
f13: install done rc=0
ii polvo-desktop 0.1.0-1 amd64
-rwxr-xr-x 1 root nogroup 12086136 /usr/bin/polvo-compositor
$ sh /tmp/f13.sh probe
drm: disponível (1 saída(s) em /dev/dri/card0)
gbm: disponível (alocador em /dev/dri/card0)
egl: disponível (display+renderer em /dev/dri/card0)
sessão: disponível (sessão libseat criada)
udev: disponível (1 GPU(s) no seat seat0)
libinput: disponível (contexto libinput criado)
$ sh /tmp/f13.sh run
polvo-compositor: socket wayland: wayland-1
polvo-compositor: libinput no loop: true
polvo-compositor: notificador libseat no loop: true
polvo-compositor: compositores de saída (DRM): 1
polvo-compositor: XWayland lançado
polvo-compositor: shell sobre polvo-compositor
polvo-compositor: sessão encerrada   # SIGTERM limpo
# watch (ciclos 4–6): CRTC card0-Virtual-1 connected +
# enabled em todos os snapshots; thread principal em
# do_epoll_wait; fds 35 → 43–56 conforme os clientes
# conectam; XWayland :0 vivo; dmesg limpo.
# foot: conecta, handshake completo (avisos de protocolos
# ausentes), vivo 4+ min; foot2 idem (ciclo 6).
# wl-copy rc=0 (set_selection roundtrip OK); wl-paste
# rc=124 (timeout — sem oferta: clientes sem foco são
# negados pelo gate de foco do Smithay 0.7, por desenho).
# firefox-esr sob XWayland :0: processo principal +
# content processes (socket, tab, rdd) vivos; o backend
# Wayland dele não inicia ("Failed to open Wayland
# display, fallback to X11").
```

Limites do harness (registrados, não contornados): o
screendump do QEMU congela quando o compositor assume o
DRM (md5 idêntico); `screendump ... virtio-gpu-pci` dá
"Device 'virtio-gpu-pci' not found" (o argumento é o id
do dispositivo, não o tipo) e `info display` não existe
no HMP do QEMU 8.2.2. O runtime reiniciou no meio do
ciclo 5 (a VM morreu; QEMU/OVMF/mtools sumiram — o
replay do sistema segurava o lock do apt com um
`apt-get update` lento; o QEMU 8.2.2 foi restaurado com
`dpkg -i` dos `.deb` do cache do apt, sem tocar no
replay). Bugs de harness corrigidos: `SUDO` com pipe em
variável; `tee` com `wl-copy` daemonizado (deadlock);
logs do FAT em append lendo o socket do ciclo anterior.

## Próxima tarefa — Fase 13 (compositor próprio) / prova das Fases 2–9

1. Provar as Fases 2, 3 e 4 no alvo: `polvo-shell` subindo numa
   sessão Niri (ISO do Polvo OS ou máquina com Wayland), com
   painel e dock visíveis, overview/grade abrindo, eventos do
   Niri chegando (janelas/workspaces reais), foco/fechar/mover
   funcionando, `present_shm` e GLES apresentando quadros; e
   registrar saídas detectadas, `configure` recebido e
   fechamento. Sem isso, as Fases 2, 3 e 4 continuam parciais no
   que depende de hardware real. Reconferir o protocolo IPC
   contra o Niri 26.x do alvo.
2. Provar a Fase 5 no alvo: NM (estado, redes, conexão Wi-Fi),
   BlueZ (dispositivos, parear), PipeWire (volume/mudo no sink
   real), UPower (bateria, perfil), Polkit (ação privilegiada
   pedindo autenticação), teclas ABNT2 na sessão real (incl.
   `ç` e acentos), ícones SVG na grade, loop por poll recebendo
   eventos Wayland reais.
3. Provar a Fase 6 no alvo: toggles com serviços reais, brilho
   em backlight real, notificações de apps reais (decisão mako
   vs servidor próprio), lock/unlock com logind real,
   `polvo-settings` na sessão, reload ao vivo da config.
4. Fase 7: provar no alvo — `preferred_scale` real em saída
   1.5x (painel nítido, tamanho lógico correto), painel em 2x
   (tamanho correto via `set_buffer_scale`/viewport), 2
   monitores com escalas diferentes, troca de saída em tempo de
   execução (redesenho por `resize_if_needed`), apps GTK
   (Thunar/Epiphany) e Flatpak na grade, janelas X11 via
   xwayland-satellite, suspender/retomar (re-`configure` →
   redesenho). Área de transferência e DnD no compositor
   próprio foram implementados na Fase 12 (`wl_data_device`,
   ver ADR 0022) — falta provar em app real no alvo.
5. Fase 8: provar no alvo — quadros GLES no compositor
   (fps/vsync), latência tecla→quadro, tempo de abertura da
   grade, CPU em repouso na sessão real, sessão longa com
   serviços reais, cache de sombra com muitas janelas de
   tamanhos distintos no overview.
6. Fase 9 (resto): provar no alvo — login gráfico selecionando
  "Polvo Desktop" no LightDM, Niri real com o `niri-polvo.kdl`,
  `polvo-shell` subindo por `spawn-at-startup`, painel/dock
  visíveis, volta para a sessão Niri; executar o `debian/rules`
  via `debuild` quando houver o toolchain.
7. Fase 13 — CONCLUÍDA com limite honesto (prova no alvo
  em VM QEMU/virtio-gpu: sessão local sobe e sai limpa,
  probe DRM/GBM/EGL/libseat/libinput OK, clientes Wayland
  reais conectam, Firefox ESR roda sob XWayland — ver ADRs
  0024 e "Limite honesto da Fase 13"). Próximo passo do
  compositor (Fase 14, a definir): instrumentar o servidor
  (logger env_logger — hoje `log::warn!`/`log::debug!` não
  vão a lugar nenhum), provar o quadro com conteúdo (VNC
  ou contador de quadros), a tecla no cliente focado real,
  o clipboard entre clientes focados reais, o DnD iniciado
  pelo servidor, a ponte X11 ↔ Wayland e o login gráfico
  na sessão do compositor próprio — depois, o mesmo no
  hardware real (Ironlake); quebrar o `ServerState` em
  módulos quando ele crescer de novo.

## Fase 35 (preparação, 2026-12-17/18) — instalação no HD, atualizador, tela de bloqueio

Escopo aprovado pelo usuário: provar instalação no HD em VM, desenhar o
atualizador e (item novo) tela de bloqueio com relógio estilo
midnight-tick-tock. Nada compilado nem publicado nesta preparação.

- **Instalação provada com defeitos graves** (evidência
  `docs/evidence/fase35/instalacao/`, screendumps 01–115): sistema
  instalado boota sem ISO até o greeter, GNOME abre (prova de login em
  overlay descartável), teclado GNOME br+abnt2, horário -03, 4 sessões,
  driver/firmware Wi-Fi e git presentes. Defeitos: usuário criado no
  instalador some (só resta a conta live polvolunarck), apt/GRUB travam
  pedindo mídia em /media/cdrom sem rede, instalador não abre pelo ícone
  (falta dbus-x11), instalador em texto/inglês com textos <ERR>,
  instalado em inglês (LANG=C.UTF-8, hostname debian, teclado do
  sistema br sem abnt2), sem fontes apt do Debian (loja vazia, sem
  caminho de atualização). Correções preparadas em
  `docs/evidence/fase35/staging/` (preseed pt_BR/ABNT2/espelho,
  polvo-finish-install.sh, debian.sources), não publicadas nem provadas
  no d-i.
- **Atualizador desenhado** (`docs/evidence/fase35/atualizador/DESENHO.md`,
  ADR 0047): repo apt nosso no GitHub Pages (suite `polvo`, assinatura
  GPG, metapacote `polvo-os`), botão via GNOME Software+PackageKit com
  offline update (app próprio como plano B), trava kernel×driver pelo
  grafo de dependências (metapacote da fase pede linux-image exato +
  driver da mesma versão; sem driver compilado, kernel novo não entra),
  kernel antigo no GRUB, reparo em falha, live não atualiza sistema.
- **Tela de bloqueio desenhada + staging**
  (`docs/evidence/fase35/bloqueio/`): GNOME = extensão nossa sobre o
  screen shield (~95% de fidelidade; Mutter não tem ext-session-lock),
  Niri/Polvo = gtklock + módulo polvo-clock (~90–95%), compositor
  próprio sem trava real ainda. Achado: overlay LockScreen atual do
  polvo-shell não é trava real. Mock visual em
  `bloqueio/mock-bloqueio-relogio.png` (mock, não tela real).
- Próximo passo depende do sim dele: corrigir a instalação e publicar
  fase com as correções (reprovando instalação na VM com e sem rede),
  depois repo apt/atualizador e tela de bloqueio nas fases seguintes.

## Fase 36 (2026-12-18/19) — republicada oficial, instalação AINDA FALHA, correção aguardando reenvio

Estado em 2026-12-19 ~11:45 -03. **A Fase 36 não está fechada e a
ISO atual não deve ser usada para instalar.**

- **Republicação:** a correção `fd13773` (não apagar
  `/tmp/.polvo-user-pass`, pois o finish roda 2×) foi reenviada e a
  Fase 36 foi republicada oficial na tag `fase-36` (Latest), build
  `50470038211` success. ISO `polvo-os-fase36.iso` SHA256
  `bfe5f2adb243c6f558d09b6068463a93f7a26150326258673badcded1a53b061`
  em `<workspace>/polvo-os-test31/`. Greeter live provado na VM com
  relógio -03; texto do greeter live observado em inglês ("Log In").
  Evidência: `docs/evidence/fase36/prova-fecho2/VERIFICACAO-fecho2.md`.
- **Prova de instalação COM REDE — FALHOU**
  (`docs/evidence/fase36/prova-fecho2/com-rede/RELATORIO.md`):
  instalador em texto pt_BR, usuário criado, conta live removida,
  greeter do instalado pt_BR com relógio -03, teclado ABNT2, fontes
  apt, firmware/módulos Wi-Fi e sessões conferidos offline. Mas a
  instalação **não chega à tela final** (volta ao menu do
  finish-install e fica lá) e o **login do usuário criado é
  impossível** ("senha errada"; shadow bloqueado, sem senha gravada),
  apesar de o log dizer "aplicada".
- **Causa raiz provada:** `printf … | in-target chpasswd` perde o
  stdin para o debconf (`DEBCONF_READFD=0` — o stdin do `in-target`
  é o canal debconf, que consome a linha usuário:senha); o
  `chpasswd` do alvo não recebe nada, o pipeline retorna 0 e mascara
  a falha; o retorno do `late_command` abortava o resto do
  finish-install ("left unconfigured" → menu principal em loop).
- **Correção preparada e simulada localmente, NÃO enviada**
  (`docs/evidence/fase36/fix-chpasswd/`: `diff.patch`, `simular.py`,
  `resultado-simulacao.txt` — 21/21 checagens OK; arquivo em
  `docs/evidence/fase36/repo/config/includes.installer/polvo-finish-install.sh`):
  `chroot /target chpasswd` direto (sem debconf), reserva
  openssl + `chpasswd -e`, conferência do shadow sem logar
  hash/senha, script sempre sai 0 (falha vira log, não trava a
  instalação), idempotente, mantém não apagar
  `/tmp/.polvo-user-pass`.
- **Push expirado:** o envio dessa correção expirou na aprovação do
  sistema; nada foi enviado, o `main` continua em `fd13773` e a ISO
  `bfe5f2ad…` segue sendo a publicada. Aguardando o usuário
  aprovar/reautorizar o reenvio de um arquivo; depois, republicar a
  Fase 36 e reprovar a instalação.
- **Não provado:** instalação completa com e sem rede, login/GNOME/
  loja no sistema instalado, clique no ícone do instalador no live,
  Wi-Fi real e ç/acentos no hardware real.
- **Sem atualizador/tela de bloqueio ainda** — desenhados na
  preparação da Fase 35 (ver seção acima); só entram depois de a
  instalação fechar provada.

### Atualização 2026-12-19 ~20:00 -03 (fecho3)

- Correção chpasswd reenviada com aprovação: commit `196b5b0`,
  build `50515554582` success, Fase 36 republicada oficial,
  ISO SHA256 `4d70083c…b5615` conferida
  (`docs/evidence/fase36/prova-fecho3/VERIFICACAO-fecho3.md`).
- Prova COM REDE: instalação até "Instalação completada", senha do
  usuário criado funciona (greeter autentica, login TTY OK), conta
  live removida, greeter instalado pt_BR -03, ABNT2/fontes apt OK.
- **Defeito novo provado:** GNOME do instalado não abre (volta ao
  greeter) por falta de `dbus-user-session` — journal do usuário:
  `Unit dbus.service not found`, gnome-session sem bus de sessão.
  Correção preparada no clone local (package-lists +dbus-user-session);
  push expirou na aprovação do sistema, nada enviado.
- Sem rede ainda não provada; loja/terminal no GNOME não provados;
  ícone do instalador atrás do login live. **ISO 4d70083c não deve
  ser usada para instalar.** Próximo: sim dele p/ reenviar 1 arquivo,
  republicar e reprovar com/sem rede com GNOME abrindo.

### Atualização 2026-12-19 ~23:30 -03 (fecho4) — FASE 36 FECHADA na VM

- Correção dbus-user-session reenviada com aprovação do usuário
  (20:09 -03): 1 arquivo, commit `bd0b03a`, build `50552015955`
  success, Fase 36 republicada oficial (tag `fase-36`, Latest,
  prerelease=false). ISO `polvo-os-fase36.iso` 1.510.326.272
  bytes, SHA256 `e59f4682…af3c7`, `sha256sum -c` OK em
  `<workspace>/polvo-os-test31/`; squashfs com
  `usr/lib/systemd/user/dbus.service`, firmware
  aic8800D80/DC e módulos Wi-Fi. Evidência:
  `docs/evidence/fase36/prova-fecho4/VERIFICACAO-fecho4.md`.
- **Instalação COM REDE provada** (`prova-fecho4/com-rede/`):
  live até greeter -03, instalador texto pt_BR até "Instalação
  completada", boot só disco, greeter pt_BR, login aceito e
  **GNOME ABRINDO** (~100s, desktop com dock/rede/relógio -03).
  Offline: só teste36, conta live removida, ABNT2,
  America/Sao_Paulo, pt_BR, debian.sources sem cdrom ativo,
  4 sessões. Loja abriu sem catálogo ainda ("nenhum dado").
- **Instalação SEM REDE provada** (`prova-fecho4/sem-rede/`):
  sem placa de rede, diálogos de sem-ethernet atravessados,
  até "Instalação completada" sem pedir mídia, login e GNOME
  abrindo (~119s), offline idêntico ao com-rede.
- **Não provado:** clique no ícone do instalador no live (atrás
  do login live), loja com catálogo carregado, terminal/probe
  de ç no GNOME, Wi-Fi real e GNOME no hardware real
  (Ironlake). Greeter live em inglês ("Log In") registrado.
- Próximo: reteste dele no hardware (gravar limpa, instalar
  pelo ícone, entrar com o usuário criado, GNOME/teclado/Wi-Fi
  pela tela); depois atualizador (35b) e tela de bloqueio.

## Fase 37 (2026-12-20) — Chromium único, preparada localmente, NÃO enviada

- **Escopo:** Chromium (pacote Debian) como único navegador;
  remover firefox-esr, epiphany-browser e libavcodec61; branch
  nova a partir da main (`bd0b03a`), sem publicar release e sem
  mexer na main.
- **Trigger conferido:** workflow só dispara em push na `main`
  (paths auto/config/workflow/FASE) e `workflow_dispatch`; o passo
  Publish cria release oficial. Push em branch não builda nem
  publica → bump FASE 36→37 seguro na branch; disparar
  manualmente publicaria release, por isso não foi disparado.
- **Tamanhos** (índice trixie+trixie-security de 2026-12-20,
  `apt-get -s --no-install-recommends` sobre a lista inteira,
  soma de Installed-Size do fecho; evidência em
  `docs/evidence/fase37/fecho-tamanhos.txt`): entra 398.437 KiB
  (chromium, chromium-common, chromium-sandbox,
  fonts-liberation e dependências novas), sai 506.659 KiB
  (Firefox + Epiphany + WebKitGTK + libavcodec61 + órfãos),
  saldo **−108.222 KiB (−105,7 MiB instalados)**; fecho
  859→837 pacotes. Recommends do chromium-common já estavam no
  fecho (udev, libgl1-mesa-dri, upower,
  notification-daemon=mako), exceto fonts-liberation (entrou) e
  system-config-printer (fora: sem cups). chromium-l10n fora
  (118.950 KiB).
- **Conferido no .deb** chromium 156.0.8078.159-1~deb13u1:
  wrapper `/usr/bin/chromium` lê `/etc/chromium.d/*` e acrescenta
  a CHROMIUM_FLAGS; `.desktop` é `chromium.desktop`;
  StartupWMClass=chromium; postinst registra
  x-www-browser/gnome-www-browser (prioridade 40); binário
  referencia `/etc/chromium/policies`.
- **Edições locais prontas** (cópia local da branch
  `fase-37-chromium`, backup em
  `<workspace>/backups/polvo-os-fase37-20261220/`): package-list,
  app-id `chromium` no config.kdl do skel, favorito GNOME
  `chromium.desktop`, `/etc/chromium.d/polvo`
  (--ozone-platform=wayland), políticas em
  `/etc/chromium/policies/managed/polvo.json`,
  `/etc/xdg/mimeapps.list`, hook
  `0170-polvo-chromium.hook.chroot` (falha sem Chromium, com
  Firefox/Epiphany instalados, JSON inválido ou app-id antigo;
  sed idempotente no niri-polvo.kdl; alternatives), FASE=37.
  README.md e docs/installation.md ainda não editados.
- **BLOQUEIO:** aviso de segurança do sistema sobre o conteúdo do
  clone proibiu continuar git/build/teste/cópia para o
  repositório sem aprovação expressa do usuário. Nada foi
  enviado ao GitHub; main e releases intactas.
- **Não provado:** build/ISO da Fase 37, tamanho da ISO <2 GiB,
  squashfs e Chromium abrindo em Wayland na VM. Só depois da
  aprovação para prosseguir: enviar arquivo a arquivo na branch,
  e build/prova sem publicar release (o workflow atual não gera
  artefato em branch; dispatch publicaria release).


## Publicação do código-fonte (2026-12-20)

- A pedido do usuário, o código-fonte do ambiente gráfico e do
  compositor próprio foi auditado e preparado para publicação no
  repositório público `polvolunarck/polvo-desktop`, sob licença MIT.
- A criação do repositório pelo conector GitHub falhou com
  `403 Resource not accessible by integration`; após a tentativa,
  o repositório ainda não existia. A publicação só estará concluída
  depois de criar o repositório vazio, enviar os arquivos e conferir
  o resultado no GitHub.
- Entram fonte Rust, `Cargo.lock`, documentação, ADRs, benchmarks,
  compatibilidade e empacotamento Debian/sessões.
- Ficam fora a evidência bruta de `docs/evidence/` (logs,
  screendumps, discos e ISOs), `target/`, `.sysroot/` e pacotes
  `.deb` gerados localmente.
- Antes do envio, a árvore candidata foi auditada para senhas,
  hashes de senha, tokens, chaves privadas, e-mails pessoais e
  caminhos locais sensíveis; nenhum segredo foi encontrado nos
  arquivos publicados.

## Compositor: layout flutuante, snap e atalhos (2026-12-20)

Etapa do compositor próprio (ADR 0048), sobre o snapshot
publicado `56f125c`. Sem ISO/release nova; só código no
repo `polvo-desktop`.

- **Layout flutuante estilo GNOME:** janela nova abre
  flutuante centralizada na área útil (saída menos
  `panel_height`), ~2/3 da área com teto 1200×800 e
  cascata de 24 px — não mais tela cheia. Placement por
  janela (flutuante/snap esquerda/snap direita/maximizada/
  tela cheia), minimizada sem perder o placement e
  geometria de restauração guardada.
- **Mover/redimensionar Wayland:** `xdg_toplevel.move`/
  `resize` com grab de ponteiro validado pelo serial do
  clique, mínimo/máximo do cliente respeitados, arrastar
  maximizada restaura debaixo do cursor. Snap ao soltar
  na borda (esquerda/direita = meia tela, topo =
  maximiza), também no grab X11. Maximize/unmaximize/
  fullscreen/minimize do xdg-shell e do XWM, com estados
  no `configure` (Activated/Maximized/Fullscreen/Tiled/
  Suspended).
- **Atalhos configuráveis** via `[shortcuts]` do
  `polvo-config` (sem hardcode; inválido/duplicado avisa
  no log e é ignorado): Alt+Tab/Alt+Shift+Tab pela MRU
  (foto da ordem enquanto o Alt está pressionado,
  minimizada restaura), Super+setas snap/maximizar/
  restaurar-ou-minimizar, Alt+F4 pede o fecho ao cliente,
  Super+1..9 e Ctrl+Alt+setas trocam de workspace.
  Super+Q e Ctrl+Alt+Backspace mantidos.
- **Foco:** clique foca e traz para a frente
  (empilhamento no modelo); fechar/minimizar a focada
  passa o foco à mais recentemente usada não minimizada;
  minimizada/de outro workspace fora do render, do
  hit-test e do foco de teclado. Seat grudento X11 e
  fallback de menor id (ADRs 0037/0041) intactos. Fechar
  pelo shell agora pede o fecho ao cliente em vez de
  remover o modelo e deixar o cliente órfão.
- **Código novo fora do `server.rs`:** `layout.rs`
  (geometria pura), `grab.rs`, `shortcuts.rs` e
  `window_ops.rs`; `server.rs` só wiring (+114 linhas
  líquidas, 5.779 → 5.893). Sem dependência externa nova
  (só `polvo-config`, interna); pins intocados.

**Provado em teste automatizado** (cliente Wayland
in-process, padrão existente): abertura flutuante
centralizada com cascata, move com snap esquerdo, snap
topo/direito/esquerdo, resize com configure e mínimo,
maximize/fullscreen/minimize a pedido do cliente com
restauração, arrastar maximizada, Alt+Tab cíclico e
restaurando minimizada, Alt+F4 + foco após fechar pela
MRU, atalhos de workspace escondendo/mostrando janela,
clique focando e trazendo para a frente, atalhos de
saída e reconfiguração pela config. Números na ADR 0048
e no relatório da etapa.

**NÃO provado:** VM e hardware real (arrastar com mouse
real, snap visual, clientes reais como foot/GTK/
Chromium, Ironlake) — sem QEMU neste host e com o botão
do mouse da VM nunca provado chegando ao libinput
(Fases 17–23), a prova visual fica pendente para a VM/
hardware; não declarar funcionando no alvo antes disso.
Fora de escopo mantido: animações, tela de bloqueio,
dmabuf, xdg-decoration/fractional-scale/viewporter,
tiling, layout multi-monitor.

## Compositor: protocolos — decoração, escala fracionária e extras (2026-12-20)

Etapa do compositor próprio (ADR 0049), sobre a etapa de
layout flutuante (ADR 0048). Sem ISO/release nova; só
código no repo `polvo-desktop`. Tudo do Smithay 0.7.0
pinado, sem dependência externa nova (feature `unstable`
do `wayland-protocols` explícita; `polvo-text` interno
para o título da barra).

- **xdg-decoration (SSD):** cliente que cria o objeto e
  não pede modo recebe barra do servidor (32 px, título,
  botões minimizar/maximizar/fechar funcionais, arrastar
  pela barra com snap, duplo clique maximiza, bordas
  redimensionam); quem pede `client_side` é respeitado;
  sem objeto, sem barra nossa (sem decoração dupla).
  Geometria do modelo é o quadro externo; o `configure`
  pede o conteúdo (quadro − barra). Render por
  retângulos sólidos reusados + título em cache, sem
  alocação da decoração por quadro.
- **fractional-scale + viewporter:** escala preferida da
  saída primária anunciada e atualizada quando muda;
  tamanho lógico no modelo = destino do viewport ou
  buffer/`buffer_scale`. Cliente sem os protocolos,
  inalterado.
- **Extras:** xdg-activation (token de uso único, 10 s,
  foca restaurando e trocando de workspace),
  primary-selection entre clientes Wayland (sem ponte
  para o X11 — a decisão da Fase 21/ADR 0040 continua) e
  cursor-shape sobre o cursor software (categorias de
  forma + escondido; sem tema nem cursor de superfície
  do cliente).
- **Código novo fora do `server.rs`:** `decoration.rs` e
  `protocols.rs`; `server.rs` só wiring.

**Provado em teste automatizado** (cliente Wayland
in-process): negociação SSD padrão/CSD/`unset_mode` com
configure e posição do conteúdo, botões
maximizar/restaurar/minimizar/fechar, arrasto pela barra
com snap, duplo clique, resize pela borda, título
rasterizado uma vez por título/foco/largura, escala
fracionária anunciada (120) e atualizada (180), destino
do viewport e `buffer_scale` como tamanho lógico com
hit-test, ativação focando uma vez só (token reusado/
fabricado ignorado), seleção primária oferecida e lida
por outro cliente sem virar clipboard, cursor-shape
mudando a forma e escondendo. Contagens e toolchains no
relatório da etapa/ADR 0049.

**NÃO provado:** VM e hardware real (barra na tela,
botões com mouse real, foot/GTK/Chromium negociando
SSD/CSD, escala fracionária em monitor real, forma do
cursor visual) — sem QEMU/GPU neste host. Fora de escopo
mantido: session-lock, dmabuf, menu de janela, tiling,
multi-monitor; escala da saída ainda sem caminho de
configuração em produção.

## Compositor: workspaces dinâmicos e overview por IPC (2026-12-20)

Etapa do compositor próprio (ADR 0050), sobre os protocolos
(ADR 0049). Sem ISO/release nova; só código no repo
`polvo-desktop`. Sem dependência externa nova.

- **Workspaces dinâmicos estilo GNOME:** sempre um vazio no
  fim da lista de cada saída (abrir/mover janela para ele faz
  nascer o próximo); vazio sem nome do meio é removido e os
  índices compactam, exceto o ativo (fechar a última janela
  onde você está não te joga para outro workspace; ele some
  ao sair) e os nomeados via IPC. Índice inexistente não
  cria nada (Super+9 com dois workspaces não faz nada;
  Ctrl+Alt+setas param no vazio do fim). Janela nova abre no
  workspace atual. Trocar foca a janela mais recentemente
  usada do destino (minimizada não restaura pela troca);
  workspace vazio desfoca, sem foco preso. Focar janela de
  outro workspace troca para ele e desminimiza.
- **Mover janela:** Super+Shift+1..9 e Ctrl+Alt+Shift+setas
  (configuráveis em `[shortcuts]`: `move_window_prefix`,
  `move_window_previous`, `move_window_next`), seguindo a
  janela. A ação do shell via IPC não segue e o foco da
  origem é corrigido.
- **Overview ligado ao compositor via IPC próprio:** o
  compositor escuta `$XDG_RUNTIME_DIR/polvo-compositor.sock`
  falando o mesmo fio do IPC do Niri (tipos do `polvo-ipc`,
  mais `is_minimized` e o evento `OverviewToggle`), servido
  sem bloquear no tick de 16 ms (`ipc_server.rs`); a sessão
  exporta `POLVO_COMPOSITOR_SOCKET` e o `polvo-shell` do
  autostart passa a receber janelas/workspaces REAIS
  (painel/dock/overview deixam de subir vazios na sessão do
  compositor próprio). Toque em Super (pressionar e soltar
  sem outra tecla/clique; `overview_tap` na config) alterna
  o overview; cartões de todos os workspaces com título,
  app, ícone, workspace e minimizada/em foco; clicar numa
  janela foca trocando de workspace se preciso e fecha;
  clicar numa pílula troca e o overview fica aberto; Esc
  fecha. **Sem miniaturas** (custo/risco no Ironlake —
  decisão na ADR 0050).
- **Animações adiadas:** abrir/fechar/troca animados
  exigiriam interpolar no plano de render e desenhar dois
  workspaces ao mesmo tempo — invasivo no caminho quente
  para esta etapa; fica para etapa própria, desligável pela
  config `animations` existente. Troca continua imediata.
- **Código novo fora do `server.rs`:** `ipc_server.rs` e a
  política em `workspace.rs`; servidor só wiring.

**Provado em teste automatizado:** ciclo de vida dinâmico
(criação do vazio do fim, compactação ao fechar, ativo vazio
mantido até sair, índice inexistente sem criar), janela nova
no atual, foco MRU ao trocar e `focus_window` trocando de
workspace, mover seguindo/sem seguir com foco corrigido,
atalhos de mover e toque em Super no harness Wayland
in-process, e o fluxo do overview por socket Unix real
(cliente IPC de verdade: estado inicial com minimizada,
focar janela de outro workspace, trocar de workspace,
requisição inválida com `Err` honesto). Contagens e
toolchains no relatório da etapa/ADR 0050.

**NÃO provado:** VM e hardware real (toque em Super abrindo
o overview na tela, cliques com mouse real, shell externo
com painel/dock/overview visíveis na sessão, Ironlake) —
sem QEMU/GPU neste host. Multi-monitor continua sem layout
(política por saída, uma saída de layout). Sem shell
externo, o toque em Super só registra o pedido.

## Compositor: animações simples e baratas (2026-12-20)

Etapa do compositor próprio (ADR 0051), sobre os
workspaces dinâmicos (ADR 0050) — as animações adiadas
naquela etapa. Sem ISO/release nova; só código no repo
`polvo-desktop`. Sem dependência externa nova.

- **Abrir** (180 ms): escala 0,92 → 1 sobre o centro +
  alfa, no primeiro buffer do toplevel. **Fechar**
  (160 ms): fantasma-silhueta do quadro (corpo na cor do
  tema + barra SSD capturada) encolhendo e sumindo — o
  conteúdo não é preservado, porque a superfície morta é
  limpa pelo Smithay e não há snapshot pronto; limite
  honesto na ADR. **Minimizar/restaurar** (180 ms):
  escala/alfa com a janela desenhável durante a animação
  e foco/estados imediatos no modelo.
  **Maximizar/restaurar/snap** (180 ms): geometria
  interpolada no desenho (configure do tamanho final sai
  já; tela cheia imediata).
- **Troca de workspace** (220 ms): deslize horizontal
  desenhando os dois workspaces (painel/dock não
  deslizam), por atalho, IPC do shell, ativação, mover
  seguindo e shell embutido — o modelo regista a troca e
  o servidor consome no tick. Foco e hit-test mudam já;
  nova troca no meio redireciona as camadas sem salto e
  sem travar a entrada. Nova ação na janela também parte
  do visual corrente; arrastar cancela a animação dela.
- **Desligável** pela config `animations` (o compositor
  passa a honrá-la): desligado = comportamento imediato
  anterior, sem transform nem fantasma, custo zero. Sem
  animação ativa, nenhum quadro é pedido pelas animações;
  o dano marcado é a região animada (o tracker do
  `DrmCompositor` já danifica elemento movido/com alfa
  mudado). Sem FBO/textura nova nem alocação nova por
  quadro além dos `Vec` do plano que já existiam; custo
  estimado no Ironlake na ADR (alfa na área da janela por
  ~180 ms; até ~2× fragmentos no deslize por ~220 ms).
- **Código novo fora do `server.rs`:** `animation.rs`
  (interpolação pura, estado, tick, fantasma); servidor
  só wiring e os tipos do plano com alfa/escala.

**Provado em teste automatizado:** interpolação
início/meio/fim e redirecionamento (geometria,
minimizar↔restaurar, deslize com volta e terceiro
workspace), abertura com alfa/escala no plano, os dois
workspaces no plano durante o deslize com foco imediato
e hit-test do modelo, maximizar/snap com escala
interpolada, minimizar ainda desenhável e fora do plano
no fim, fantasma após a janela sair do modelo sumindo
no fim, e config desligada imediata em tudo. 461 testes
aprovados nas duas toolchains (stable 1.100.1 e Rust
1.85.1; eram 445), clippy `--all-targets -D warnings` e
`fmt --check` limpos nas duas.

**NÃO provado:** VM e hardware real (animação vista na
tela, suavidade/vsync, custo no Ironlake, visual do
fantasma) — sem QEMU/GPU neste host. Conteúdo da janela
fechada não é preservado no fantasma (silhueta), título
da barra fora do fantasma e fantasma na frente das
janelas, não na posição exata de empilhamento.

## Compositor: tela de bloqueio com relógio + dmabuf (2026-12-20)

Última etapa da lista, autorizada pelo usuário em
2026-12-20 11:46 -03. ADR 0052
(`docs/decisions/0052-tela-bloqueio-relogio-dmabuf-compositor.md`).

- **Trava real no compositor próprio, duas vias um estado
  só** (`lock.rs`): interna com o relógio aprovado na
  Fase 35 (preto sólido, `HH:MM:SS` gigante a ~80% da
  largura, branco quente, segundos cinza apagado,
  dois-pontos de quadradinhos coral, campo de senha em
  pílula só ao digitar) e `ext-session-lock-v1` para
  cliente de trava externo (gtklock). Travado: plano de
  render vazio, sem foco nas janelas, ponteiro sem
  alcançar cliente, grabs cancelados, atalho nenhum
  funciona (nem sair).
- **Autenticação PAM** (`pam.rs`, FFI direto na
  `libpam.so.0`, sem crate nova; serviço
  `polvo-compositor` em `packaging/pam.d/`, reserva
  `login`): thread separada, senha zeroizada, erro
  genérico sem motivo, nada de senha/hash em log. Testes
  com autenticador falso, nunca PAM real.
- **Fonte:** subset só-dígitos da Noto Sans Condensed
  Black (a do mock), 3,2 KB OFL família "Polvo Clock",
  versionada em texto (`.ttf.b64`) e embutida no binário
  pelo `build.rs`; falha de carga cai para a sans
  negrito do sistema com aviso. Relógio repinta
  1×/s com dano só no retângulo dele; sem mudança, nenhum
  quadro.
- **Como trava:** `Super+L` (configurável em
  `[shortcuts] lock`), inatividade (`[lock]
  idle_timeout_seconds`, padrão 300, 0 desliga), botão
  Bloquear do shell e sinal `Lock` do logind
  (`SetLockedHint` ao travar/destravar; sinal `Unlock`
  não é honrado — desbloquear exige a senha).
- **Overlay falso do shell removido:** botão Bloquear
  pede a trava real (compositor embutido consome no tick;
  standalone no Niri lança `swaylock -c 000000` ou mostra
  o erro). Nenhum caminho finge bloquear.
- **dmabuf ligado** (`dmabuf.rs`): global
  `zwp_linux_dmabuf_v1` só com GPU, formatos do renderer,
  importação testada por buffer (falha = erro do
  protocolo, cliente cai para shm). Sem tranche de
  scanout/direct scanout ainda.

**Provado em teste automatizado:** travar esconde
janelas e bloqueia tecla/clique/atalho de sair, senha
errada mantém travado, certa destrava e devolve
plano/foco, `Super+L`, inatividade (e 0 nunca),
protocolo com `locked`/configure/foco/destravar e
recusa com a interna ativa, dmabuf ausente sem GPU,
cores do relógio por pixel e visual conferido contra o
mock. 476 testes aprovados nas duas toolchains (stable
1.100.1 e Rust 1.85.1; eram 461), clippy
`--all-targets -D warnings` e `fmt --check` limpos nas
duas.

**NÃO provado:** PAM real, quadro da trava na
VM/hardware (tamanho na tela dele, ç/acentos em ABNT2
real, segundo monitor, suspender e voltar travado),
gtklock real contra o protocolo, dmabuf com cliente
real no Ironlake/llvmpipe, logind real
(sinal/`LockedHint`) e swaylock na sessão Niri.

## Compositor: prova na VM com clientes reais (2026-12-20)

Pedido do usuário ("prova", 2026-12-20 16:46 -03).
Relatório completo e screendumps em
`docs/evidence/prova-compositor-vm/` (`RELATORIO.md`).
Método: ISO Fase 36 live no QEMU TCG (virtio-gpu/tablet,
1280×800), binário atual da árvore instalado na VM por
disco FAT, sessão LightDM/autologin com usuário de teste
descartável, entrada HMP sendkey + QMP absoluto. Sem
ISO/release nova, sem tocar no `polvo-OS`.

**Defeito grave achado e corrigido:** redimensionar o
`foot` (e abrir o Mousepad GTK) fazia a janela sumir —
processo vivo e janela no modelo, sem desenho e sem
recuperação. Causa: `buffer_surfaces` guardava todos os
buffers da superfície e destruir o buffer substituído
(double-buffer normal de cliente real) desmapeava a
superfície inteira. Correção em `server.rs`: só o buffer
atual fica no mapa; teste de regressão
`destroying_superseded_buffer_keeps_surface_mapped`
(falhava antes, passa depois). **477 testes nas duas
toolchains**, clippy/fmt limpos; binário corrigido
reinstalado na VM e o resize/GTK passaram.

**Provado na VM (screendump por item):** sessão com
shell (painel/dock) e `foot` do autostart; GTK real
(Mousepad CSD) desenhado e digitando; janela flutuante
centralizada com barra SSD; arrastar pela barra,
redimensionar pela borda, snap esquerda/direita/topo
(teclado e arrasto), maximizar/restaurar/minimizar por
atalho e pelos botões, botão fechar; Alt+Tab (inclusive
restaurando minimizada) e Alt+F4 com diálogo modal GTK;
Super+1..9 (9 inexistente é no-op), mover janela de
workspace seguindo-a com workspace vazio nascendo no
fim; toque em Super abrindo a overview e clique no
cartão trocando de workspace/foco; animações visíveis
em sequência (maximizar e deslize de workspace) e
desligadas por `animations = false` sem quadro
interpolado; Super+L com o relógio gigante, senha
errada recusada e senha certa destravando pelo PAM
real.

**Defeitos registrados, não corrigidos:** janela CSD
GTK cresce a cada configure até sair da tela (geometria
xdg/sombra ignorada); dock atrás de janela
snap/maximizada; título fantasma no painel ao trocar
foco; overview só no canto superior esquerdo;
`active_window_id` do workspace de origem velho no IPC
após mover janela.

**NÃO provado:** hardware real/Ironlake e suavidade/
custo das animações; cliente dmabuf real (só anúncio
do global, 96 formatos); gtklock real, trava por
inatividade, suspender travado, segundo monitor, ABNT2
físico; cliente X11 desenhando; fractional-scale,
viewporter, primary-selection e xdg-activation com
clientes reais.

## Tema visual do mockup (2026-12-20, ADR 0053)

Pedido do usuário com duas imagens de referência (desktop
e overview, 1280×720). Aplicado: paleta exata (painel
sólido `#0a0a0e`, dock translúcido raio 22, accent azul
`#7ea2ff` padrão, janela escura/clara, papel de parede
gradiente 160° de três paradas com círculos suaves);
painel 32 com pílula Atividades + indicador de workspaces,
data/hora centrada e pílula única de indicadores; dock
flutuante centrado com tiles coloridos, grade à direita
após separador e ponto de app aberto; janelas SSD ~60%×60%
iniciais, raio 12, sombra por foco, barra 44 com título
centrado e só fechar circular; overview tela cheia
centrada (busca, miniaturas de workspace com anel, cartões
~440×270 com anel e nome abaixo, dock embaixo); bloqueio
sobre fundo preto sólido (pedido dele) com relógio que cabe em
qualquer largura; Inter 400/500/600 em subconjunto latino
embutido (OFL, ~137 KB de TTF). Medidas em
`crates/polvo-shell/src/metrics.rs`. `dock_size` saiu da
config (campo antigo é ignorado).

**Defeitos da prova VM corrigidos:** dock atrás de janela
snap/maximizada (layer `Top` + região de entrada só na
pílula); overview só no canto (reescrita centrada); título
fantasma no painel (fundo sólido + `Clear`, sem título);
janela CSD GTK crescendo a cada configure
(`set_window_geometry` honrada no modelo/posição/hit-test,
com teste de regressão); `active_window_id` velho ao mover
seguindo; relógio de bloqueio cortado (pares reais
medidos, teto de 92% da largura).

**Provado:** testes in-process/snapshot de cena
(painel/dock/overview), renderer de software e GLES
compilando com gradiente de três paradas e pesos, capturas
PNG pelo backend de software comparadas com as referências
(`docs/evidence/visual/{desktop,overview,bloqueio}.png`,
fora do git; exemplo `visual_capture` reproduz), benchmark
antes/depois sem regressão nem alocação por quadro
(`docs/benchmarks/visual.md`).

**NÃO provado:** o visual em GPU/hardware real (Ironlake)
e em VM com o novo tema — shader do compositor (papel de
parede, sombra SDF, barra, recorte de cantos) só compilou;
custo por quadro no alvo; miniatura real de janela na
overview (não implementada de propósito — cartão fiel com
ícone/título reais, limite na ADR 0053); dock da overview é
réplica desenhada, sem clique próprio; snap mantém
raio/sombra; CSD/X11 sem raio/sombra nossos.

## Fase 37 — ambiente novo no Polvo OS (2026-12-20, upload pendente)

Pedido do usuário 2026-12-20 18:47 -03 ("coloque o sistema no
polvoOS"). Numeração decidida: **Fase 37 = ambiente/compositor
novos na ISO** (etapas 1–6 + visual do mockup + bloqueio
preto); a preparação Chromium só local (antes chamada Fase 37,
branch não enviada) fica para depois e renumera (38 ou a
seguinte livre). Sem Chromium, sem remover Firefox/Epiphany,
GNOME continua padrão, kernel pinado 6.12.117+deb13-amd64.

**Provado:** 483 testes nas duas toolchains (stable 1.100.1 e
Rust 1.85.1), clippy/fmt limpos; `.deb` novo em release
1.85.1, 9.408.668 bytes, SHA256
`de52c799ef96fbfc14df3b1e2828d8b5bcdacdee4ce841a8c232103f43d7947d`,
com sessões, `niri-polvo.kdl`, `/etc/pam.d/polvo-compositor` e
licenças OFL (o `build-deb.sh` não incluía o PAM nem as
licenças — corrigido). VM sobre a ISO Fase 36 com `dpkg -i`
do `.deb` novo: sessão do compositor com visual novo
(painel/dock/foot SSD), overview centrada, Super+L com
bloqueio preto e relógio gigante, desbloqueio por PAM real,
44 quadros apresentados e 0 falhas. Evidência em
`docs/evidence/fase37-ambiente/` (RELATORIO.md + capturas).

**NÃO publicado:** o upload binário do `.deb` para
`config/packages.chroot/polvo-desktop_0.1.0-1_amd64.deb` no
repo `polvolunarck/polvo-OS` exige o editor web (o conector
GitHub só envia texto UTF-8) e não foi feito neste assento.
Depois do upload: bump `FASE` 36→37, build oficial, release
Latest tag `fase-37`, conferir ISO/squashfs/boot. Hardware
real/Ironlake e Wi-Fi real seguem sem prova.

### Fechamento da Fase 37 (2026-12-20 noite)

Upload do `.deb` feito pelo navegador (commit `afd1b9c`,
9.408.668 bytes) e bump `FASE` 36→37 (commit `3376b2d`,
um envio; o build intermediário do upload foi cancelado
pela concorrência do workflow). Release oficial **"Polvo OS
— Fase 37"**, tag `fase-37`, Latest, sem selo de
pré-release: https://github.com/polvolunarck/polvo-OS/releases/tag/fase-37
ISO `polvo-os-fase37.iso`, 1.511.817.216 bytes, SHA256
`23773e2f242f4b11f9224f0f6d3382dcfd94d011d39ec53eb10957483e727bed`,
baixada em `~/workspace/polvo-os-test32/`, `sha256sum -c` OK.

**Squashfs conferido:** binários `polvo-compositor`
(17.173.824) e `polvo-shell` (14.237.424) com hashes
idênticos aos do `.deb` novo (`9a45d79c…`, `777a186f…`),
`/etc/pam.d/polvo-compositor`, 4 sessões
(gnome/niri/polvo/polvo-compositor), `user-session=gnome`
sem autologin, teclado br/abnt2, America/Sao_Paulo,
firmware aic8800D80 (18) + aic8800DC (22),
firefox-esr e epiphany-browser presentes, sem chromium.

**Boot VM da ISO nova** (QEMU TCG, virtio-gpu 1280×800,
evidência `docs/evidence/fase37-ambiente/vm-fase37/`):
greeter com usuário `polvolunarck` e relógio -03 sem
panic; sessão do compositor próprio (autologin de usuário
de teste descartável) com visual novo — painel Atividades
+ data/hora centrada, dock flutuante, foot SSD arredondado
só fechar; overview centrada clicando em Atividades;
Super+L com bloqueio preto sólido e relógio gigante;
desbloqueio pela senha via PAM real de volta ao desktop;
42 quadros apresentados, 0 falhas.

**NÃO provado:** instalação da Fase 37 no HD (a prova de
instalação com/sem rede foi da Fase 36; o instalador não
mudou, mas não foi reprovado nesta ISO), hardware
real/Ironlake, Wi-Fi real conectando pela tela, ç/acentos
físicos, GNOME no PC real, loja com catálogo.

## Etapa visual 2 — telas restantes (2026-12-20, ADR 0054)

Grade de apps, configurações rápidas (popup 380, sliders e
6 tiles com estado real, Não perturbe/Modo avião
persistidos), calendário/notificações (popup 740, banner
no topo suprimido por Não perturbe), lançador/busca
(cartão 620, apps + arquivos recentes reais),
bloqueio/desbloquear e Configurações gráficas (janela
clara 1000×560, cliente xdg real; CLI preservada) no
estilo do ADR 0053, a partir do zip de mockups do usuário.
Cores em `theme.rs`, medidas em `metrics.rs`, componentes
em `widgets.rs`; tema claro e accent do config valem nas
telas novas.

**Troca registrada:** o bloqueio sai do fundo preto sólido
(ADR 0052) para papel de parede escurecido 0,38 (0,62 no
desbloquear) com dois-pontos de duas cores, por instrução
mais recente do usuário. Relógio 150/600 nunca corta;
dica exata do mockup; PAM real mantido.

Defeitos: pixel claro no canto era o cursor em (0,0) antes
de mover (não desenha sem `pointer_seen`); separador do
dock 28px centrado e dock sem sombra; placa de fundo na
cor da barra contra a fresta azul nos cantos da janela
(causa em GPU não provada); padding do terminal é do foot
— `foot.ini` nosso com `pad=16x16` instalado e passado
pelo autostart.

Prova: capturas por software 1280×720 em
`docs/evidence/visual2/` (desktop, overview, grade,
quick-settings, calendario, lancador, bloqueio,
desbloquear, configuracoes; fora do git, dados de exemplo
declarados) comparadas com os mockups; testes de cena/
hit-test por tela. Benchmark antes/depois em
`docs/benchmarks/visual2.md` (renderer intocado,
alocações idênticas, tempos dentro do ruído da máquina).

**NÃO provado:** GPU/Ironlake/hardware real, PAM real na
tela nova, Wi-Fi/Bluetooth/D-Bus reais nos tiles e nas
Configurações, captura via `grim`, desligar pelo logind,
xdg em compositor real, foot com a config instalada,
troca de usuário (indisponível sem greeter, avisa na
tela). Sem ISO/release nesta etapa; só fonte/docs no repo
público.

## Fase 38 — sistema de atualizações (2026-12-20 noite)

Pedido aprovado 20:54 -03; implementa ADR 0047 (35b–35e).
Pacotes nossos versionados por fase (`polvo-os` metapacote/
trava, `polvo-os-keyring`, `polvo-os-config`,
`polvo-desktop 0.1.0+polvo38`, `polvo-aic8800dc-<kernel>`),
repo apt assinado (suite `polvo`, staging provado; público
pendente de navegador: criar `polvo-OS-apt`, Pages, secrets —
403 pelo conector), botão **Atualizar o sistema**
(PackageKit + plugin-deb, +8,6 MiB medidos; live bloqueado
com mensagem), pin −1 só `linux-image-amd64`, reparo com
polkit. Commits `3bbf2c4`/`7b68e40`/`a0c9095`/`8cc860d`.
Chave pública na ISO, fingerprint
`39F7 C3FA 5C2A EEA4 5272 8497 6DCF 4068 2A09 AD0F`; privada
cifrada só local (staging, backup offline pendente do usuário).

**Provado:** sandbox apt (assinatura, transação única, pin,
prova negativa da trava, BADSIG recusado); VM live Fase 37 +
pacotes 38 (conjunto registrado, pin segurando mesmo com
kernel 6.12.122 no security, live sem atualizar, PackageKit
active, atualização 38→38.1 pela fonte assinada, falha
meio-configurada + reparo com `apt check` limpo, vermagic/
firmware). Defeito de keyring 660 achado na VM e corrigido.

**NÃO provado:** ISO Fase 38 instalada no HD/atualização no
instalado e offline pela tela, repo público no ar, kernel
novo real (respin futuro), hardware/Wi-Fi/GNOME reais.
Detalhe: `docs/evidence/fase38/RELATORIO.md`.

### Fechamento da Fase 38 (2026-12-21)

Commit `30744df` corrigiu as duas causas do log (sed sem
guarda em `sources.list` inexistente; downgrade do desktop
na etapa binária removendo o metapacote — hook não instala
`+polvo38` no chroot, metapacote `desktop >= 0.1.0-1`,
`.deb +polvo38` em `/root/polvo-debs`). Build
50791271313 verde, release `fase-38` com ISO final
1.537.474.560 bytes, sha256 `eee262c7…25d2e0` conferido
(Latest não confirmado: rate limit + aprovação expirada).
Squashfs e VM provados (greeter, GNOME padrão, sair→greeter,
Polvo compositor, sair→greeter, Niri ativo sem visual;
Atualizar no live só mensagem em stdout — sem
zenity/notify-send na imagem, diálogo não provado).
Detalhe e capturas: `docs/evidence/fase38/RELATORIO.md` e
`docs/evidence/fase38/vm-final/`.

### Saída do compositor sem tela preta (2026-12-21, ADR 0055)

Relato dele (13:42): sair do compositor deixa tela preta
no hardware (Fase 38/Ironlake). Causa no código: `Drop` do
VT só restaurava `KD_TEXT` se o modo anterior não era
Graphics (greeter Xorg já deixa `KD_GRAPHICS`); achado na
VM: na sessão LightDM o compositor nem assumia o VT
(`/dev/tty8` 0600 EACCES, TakeDevice tty EAGAIN, KDSETMODE
sem capability EPERM). Correção: encerramento explícito
logado (autostart→loop/XWayland/libseat→DRM master→
`KD_TEXT` sempre + volta de VT se trocamos), regra udev
`70-polvo-vt.rules` (tty video 0660), postinst
`setcap cap_sys_tty_config+ep`, lançador sem `exec`, botão
Sair nas Configurações rápidas (não existia). 496 testes
nas duas toolchains, clippy/fmt limpos. VM (ISO Fase 38 +
.deb por FAT): QS Sair, Super+Q e Ctrl+Alt+Backspace →
greeter visível + reentrada; com udev+cap, log
`KD_TEXT restaurado`. `.deb` pronto em `packaging/build/`
(10.498.172 bytes, sha256 `e320d1a5…a78`). **Não provado
no hardware**; sem ISO nova (só compila quando ele
mandar). Detalhe: `docs/evidence/saida-compositor/RELATORIO.md`.
