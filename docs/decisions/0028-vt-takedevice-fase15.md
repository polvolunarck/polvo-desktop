# 0028 — Assumir o VT e abrir o DRM pela sessão (Fase 15)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 14 deixou o bloqueio central documentado (ADR 0027):
em 7 ciclos de VM o `DrmCompositor` nunca foi criado —
`Unable to become drm master` + `Permission denied` no teste
atômico, mesmo como root, mesmo com o fd em O_RDWR, mesmo com
o Niri morto e o `fuser` vazio. A hipótese restante mais forte
é que o master está com o fbcon do kernel e o kernel só o
libera quando o VT vai para modo gráfico (`KD_GRAPHICS`) — e o
compositor nunca fez gestão de VT.

A Fase 14 também deixou um segundo sintoma sem causa: o
libinput nunca recebeu um dispositivo de entrada (nenhuma
tecla chegou ao compositor em nenhuma fase de prova), mesmo
com a sessão libseat aberta.

## Referência consultada (anvil / Smithay 0.7.0)

- O crate Smithay 0.7.0 (fonte local em
  `~/.cargo/registry`) só tem um backend de sessão: o
  libseat (`src/backend/session/libseat.rs`). O trait
  `Session` (`src/backend/session/mod.rs`) tem `open(path,
  flags)` (abrir dispositivo pela sessão), `close`,
  `change_vt` (pedir a troca ao seatd/logind), `is_active` e
  `seat`. O `LibSeatSession::open` chama
  `seat.open_device(path)` — isto é o `TakeDevice`.
- O anvil (`anvil/src/udev.rs`, branch master do Smithay —
  a tag 0.7.0 não expõe o arquivo no raw do GitHub, 404):
  `LibSeatSession::new()` → sessão + notifier; dispositivos
  abertos pela sessão; libinput via
  `LibinputSessionInterface` **com `udev_assign_seat`**;
  `UdevBackend` enumera as GPUs do seat; eventos
  `PauseSession`/`ActivateSession` pausam/retomam o
  libinput e a renderização.
- O Smithay 0.7.0 **não tem gestão de modo de VT**
  (nenhum `KDSETMODE`/`KD_GRAPHICS` no crate; o antigo
  `DirectSession`, que fazia os ioctls `KDSETMODE`
  `0x4B3A`/`KDGETMODE` `0x4B3B`/`VT_ACTIVATE` `0x5606`/
  `VT_WAITACTIVE` `0x5607`, foi removido). O modo gráfico é
  trabalho do compositor: é o que o Weston, o wlroots e o
  antigo `DirectSession` fazem — `ioctl(tty, KDSETMODE,
  KD_GRAPHICS)` no tty da sessão, `KD_TEXT` de volta ao sair.

## Decisões

### 1. Assumir o VT antes do DRM (`crates/polvo-compositor/src/vt.rs`, novo)

- `VtHandle::acquire()`: abre o tty de controle (`/dev/tty`;
  sem ele, `/dev/tty{XDG_VTNR}`), ativa o nosso VT se ele
  não for o ativo (`VT_ACTIVATE` + `VT_WAITACTIVE`, só
  quando o número é conhecido via `XDG_VTNR`), lê o modo
  (`KDGETMODE`), põe `KD_GRAPHICS` (`KDSETMODE`) e confere
  o modo depois. O modo anterior é guardado e restaurado
  (`KD_TEXT`) no `Drop` — o console volta ao sair da sessão.
- Sem tty de sessão, `acquire` falha limpo (`Error::
  Compositor` com o motivo) e a sessão segue sem VT
  (registrado com `warn` no log e na linha de startup do
  binário) — o `DrmCompositor` pode então falhar em master
  como na Fase 14, mas a falha fica visível, não escondida.
- O VT **não** é posto em modo `VT_PROCESS`: a troca de VT
  continua com o seatd/logind (modo `VT_AUTO`), que já
  entrega `PauseSession`/`ActivateSession` pelo notifier.
  Assumir o controle de troca (`VT_PROCESS` + sinais) é
  trabalho futuro e conflitaria com a gestão do logind.
- Números conferidos em `/usr/include/linux/kd.h` e
  `/usr/include/linux/vt.h`: `KDSETMODE 0x4B3A`,
  `KDGETMODE 0x4B3B`, `VT_GETSTATE 0x5603`, `VT_ACTIVATE
  0x5606`, `VT_WAITACTIVE 0x5607`, `KD_TEXT 0x00`,
  `KD_GRAPHICS 0x01`.

### 2. Abrir o DRM pela sessão (`TakeDevice`), não direto

- `backend::open_drm_via_session(session, path)`:
  `Session::open(path, OFlags::RDWR)` — o seatd/logind
  abre o `/dev/dri/card*` para a sessão ativa, com as
  permissões certas. Sem sessão ativa, o seat nega e o erro
  é limpo.
- `drm_output::try_create_via_session(session)` e
  `create_drm_compositor_from_fd(fd, ...)`: o núcleo de
  criação passa a receber o fd já aberto; `try_create()` e
  `create_drm_compositor()` (abertura direta) ficam como
  caminho sem sessão — a sessão local usa a sessão quando
  ela existe e só cai para o direto sem ela.
- `backend::init_egl_via_session` / `init_egl_from_fd` /
  `open_gbm_from_fd`: o mesmo padrão para o EGL do
  `present_frame` (o renderer compartilhado também abre o
  DRM pela sessão).
- `server::init_graphics_with_session(session)` (novo) e
  `init_graphics_inner` (núcleo comum): a sessão local
  chama a variante da sessão quando ela existe.
- Por que `TakeDevice` e não open direto: o open direto
  ignora a sessão — o dispositivo pode estar com ACLs da
  sessão ativa, e o seat não sabe que o compositor o usa
  (não há pausa/retomada coordenada na troca de VT). O
  `TakeDevice` é o contrato do seat: o dispositivo é
  entregue à sessão ativa e retomado quando ela pausa. O
  open direto continua existindo para diagnóstico (`--probe`)
  e para o caminho sem sessão.

### 3. Ordem na sessão local (`local_session.rs`)

Sessão libseat → VT (modo gráfico) → gráficos via sessão →
notifier/libinput da mesma sessão. Antes, a sessão era aberta
depois dos gráficos e o DRM era aberto direto, sem VT. O
`VtHandle` vive na `LocalSession` (campo `vt_handle`): o VT
só volta a texto quando a sessão morre. O binário imprime o
status do VT na startup (`VT assumido em modo gráfico: sim
(VT N)` / `não (...)`).

### 4. `udev_assign_seat` no libinput (bug real, achado na referência)

- `backend::open_libinput(session, seat)` agora chama
  `Libinput::udev_assign_seat(seat)` antes de criar o
  backend. O `Libinput::new_with_udev` só cria o contexto;
  sem atribuir o seat, o udev nunca entrega os dispositivos
  do seat ao libinput. O anvil chama; nós nunca chamamos —
  é a causa mais provável de nenhum dispositivo de entrada
  ter chegado ao compositor nas Fases 13/14 (a sessão estava
  aberta, mas o libinput não tinha seat atribuído). Se a
  atribuição falhar, `open_libinput` devolve erro limpo e a
  sessão segue sem entrada real (registrado, não escondido).

### 5. O que acontece sem seat/tty

- Sem sessão libseat: gráficos pelo caminho direto
  (`init_graphics`), sem VT, sem libinput — a sessão sobe
  sem entrada real e sem saída gráfica garantida (o
  comportamento das Fases 11–14, sem regressão).
- Sem tty (ex.: lançado sem terminal de controle): o VT não
  é assumido, a sessão segue; o DRM via sessão ainda é
  tentado (o seat pode já ter o VT em gráfico por outro
  caminho — ex.: sessão do LightDM, onde o VT é o da sessão
  gráfica).
- Na troca de VT (sessão pausada): o notifier já existente
  (`PauseSession` → `set_session_active(false)`) para os
  quadros e o `Drop` do `VtHandle` **não** roda (a sessão
  continua viva, só pausada) — o modo gráfico fica até a
  sessão morrer; na retomada (`ActivateSession`), o dano
  total é forçado (`force_full_damage`, Fase 12). O VT em
  si é trocado pelo seatd/logind, não por nós.

## Consequências

- Dependência nova no crate: `libc` virou dependência
  normal do `polvo-compositor` (antes só dev-dependency,
  para o `raise` dos testes) — os ioctls do VT usam
  `libc::ioctl`. Nenhuma outra dependência mudou; os pins
  (calloop 0.14.4, encoding_rs 0.8.35, Smithay =0.7.0)
  continuam.
- A 1ª geração (shell sobre Niri) não muda: nada aqui toca
  o shell, o Niri ou a sessão padrão.
- A prova do quadro continua dependendo da VM (Fase 15,
  tarefa 3): se `KD_GRAPHICS` + `TakeDevice` não
  liberarem o master, a próxima hipótese é o virtio-gpu
  sem virgl não permitir modeset por userspace (ADR 0027).

## Evidência

`docs/evidence/fase15/` (harness `f15.sh`, ciclos, logs por
ciclo, `DIAGNOSIS.md`). Testes novos: `vt_mode_roundtrips`,
`vt_number_from_env_parses_and_validates`,
`acquire_fails_cleanly_without_a_tty` (`vt.rs`),
`try_create_via_session_fails_cleanly_without_device`
(`drm_output.rs`), `vt_not_acquired_without_controlling_tty`
(`local_session.rs`).
