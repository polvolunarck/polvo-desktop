# 0027 — DRM master não obtido na VM: quadro com conteúdo bloqueado (Fase 14)

Data: 2026-12-09. Estado: aceito.

## Contexto

A prova central da Fase 14 era o quadro com conteúdo do
compositor próprio (contador + vblank, ADR 0025). Em 7 ciclos
de VM (Ciclos 1–7, ISO #82, virtio-gpu sem virgl, TCG), o
`DrmCompositor` nunca foi criado: `Unable to become drm
master, assuming unprivileged mode` + `Error testing state on
device /dev/dri/card0 (Permission denied)` + `saída Virtual-1
sem compositor`. O contador registrou só falhas
(`failed_frames` 388–8.158 por ciclo, `presented=0`,
`vblanks=0`). Sem `DrmCompositor`, não há quadro, tecla,
clipboard nem login com conteúdo — todos os itens "depois do
quadro" da Fase 14 ficaram bloqueados pelo mesmo motivo.

## O que foi descartado (com evidência)

- **Niri remanescente como master**: no Ciclo 4, o `run`
  registrou antes de subir o compositor — Niri já morto
  (0 esperas), lightdm morto, `fuser /dev/dri/card0` vazio
  (nenhum processo com o dispositivo aberto) — e o master
  falhou do mesmo jeito.
- **fd só-leitura**: `create_drm_compositor` abria o
  dispositivo com `File::open` (O_RDONLY); os ioctls de
  modeset exigem escrita. Corrigido para O_RDWR
  (`drm_output.rs`, `backend.rs`: `probe_drm`, `open_gbm`,
  `init_egl`) — e o master falhou do mesmo jeito (Ciclo 5b).
- **Falta de privilégio**: o compositor rodou como root
  (`sudo -E`, Ciclo 6 — socket `wayland-1` owned by root) —
  e o master falhou do mesmo jeito.
- **Arranque manual no tty2**: o login gráfico via LightDM
  (Ciclo 7 — sessão propriamente ativada, VT próprio) subiu
  o compositor (socket criado, foot conectou) — e o master
  falhou do mesmo jeito (`failed_frames` 0 → 644 após o
  foot, `presented=0`).
- **Tempo de espera**: 2 s (Ciclo 2), 15 s + `chvt 2`
  (Ciclos 3b/4/5b/6/7) — nenhum resolveu.

## O que foi corrigido no caminho (e fica)

- Abertura O_RDWR do DRM/GBM/EGL (acima): correta por si
  (modeset exige escrita), mesmo não sendo a causa raiz.
- Contagem honesta: `output_compositor_count()` contava
  também os que falharam em `try_create` — a Fase 13 leu
  "compositores de saída (DRM): 1" como modeset provado, mas
  o `try_create` pode ter falhado sem deixar rastro (sem
  logger). Novo `output_compositor_active_count()` e o
  startup imprime `X ativo(s) de Y`. Conclusão: **a Fase 13
  nunca provou DRM master/modeset** — o CRTC `enabled` no
  sysfs é o fbcon (console), e o probe só abre o dispositivo
  (não faz modeset). Não há regressão da Fase 14: o bug
  existe desde a Fase 12 e a instrumentação da Fase 14 é o
  que finalmente o expôs.
- Novo teste: `active_output_compositor_count_is_zero_without_gpu`.

## Hipótese restante (não provada)

O master está com o fbcon do kernel e o kernel só o libera
quando o VT vai para modo gráfico (KD_GRAPHICS) — o que o
nosso compositor nunca faz (nenhum `change_vt` / gestão de
VT no código; ele roda no tty2 em modo texto). Niri (que
gere VT corretamente) chegou mais longe (falhou no renderer
EGL, não no master). Alternativa: o virtio-gpu sem virgl
nesta VM (TCG, sem KVM) não permite modeset por userspace
de jeito nenhum — o Niri também não conseguiu inicializar
renderer ("software EGL renderers are skipped", "no
allocator available for device").

## Decisão

- NÃO forçar mais ciclos cegos na mesma VM. A prova do
  quadro fica para a Fase 15, por um destes caminhos (nesta
  ordem): (1) o compositor assume o VT corretamente
  (KD_GRAPHICS + sessão ativa via libseat, abrindo o DRM
  pela sessão — `TakeDevice` — como o anvil/Smithay faz);
  (2) VM com virgl (precisa de nó DRM/GL no host — este
  host não tem `/dev/dri` nem `vkms`); (3) hardware real
  (Ironlake tem GPU — o Niri já provou saídas lá).
- O `.deb` com a correção O_RDWR + contagem honesta fica
  (7.924.216 bytes, SHA256 `b49d941b…`, polvo-compositor
  11.990.336 bytes). A release oficial v0.1 não foi tocada;
  qualquer build novo vai para a v0.2-candidate.

## Limite honesto (Fase 14)

- Quadro com conteúdo: NÃO PROVADO (0 apresentados em
  todos os ciclos; o contador prova a tentativa e a falha,
  não a apresentação).
- Tecla em cliente real: NÃO PROVADA (nenhuma tecla chegou
  ao compositor — o libinput não recebe dispositivos, mesma
  causa raiz da sessão não ativa; o foot conecta e recebe
  foco, mas sem entrada).
- Clipboard entre clientes reais: NÃO PROVADO (depende da
  tecla + do foco; o caminho OSC 52 não foi exercitado).
- DnD iniciado pelo servidor: NÃO PROVADO (não
  implementado — `ServerDndGrabHandler` vazio).
- Ponte X11 ↔ Wayland de seleções: NÃO PROVADA (não
  implementada — sem código de ponte).
- Login gráfico na sessão do compositor: PARCIALMENTE
  PROVADO — o LightDM autologin sobe a sessão
  (polvo-compositor pid 1622, socket `wayland-1`, foot
  pid 1696 conectou), mas sem DrmCompositor não há
  conteúdo nem entrada.
- Screendump: congela no fbcon quando o compositor assume
  o DRM (md5 idêntico) — limite do harness, registrado em
  todos os ciclos.
- GPU Ironlake real, desempenho real, sessão longa real:
  pendentes para o teste do usuário no hardware real.

## Evidência

`docs/evidence/fase14/`: `c1/DIAGNOSIS.md` (Niri/KDL),
`c2/DIAGNOSIS.md` (falha do `run` + sessão), `c4/DIAGNOSIS.md`
(fd só-leitura + contagem da Fase 13), `c6/DIAGNOSIS.md`
(O_RDWR + root), `c7/f14-login.log` (login gráfico),
`f14.sh` (harness: `run`, `run-root`, `lightdm-compositor`,
`niri-check`, `probe`, `watch`, `autotest`).
