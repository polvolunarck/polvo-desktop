# 0024 — Prova no alvo do compositor próprio (virtio-gpu, Fase 13)

Data: 2026-12-09. Estado: aceito.

## Contexto

As Fases 10–12 deixaram o compositor próprio funcional
in-process e como sessão local, com a ressalva honesta "só
no alvo": quadro real com GPU (vsync, dano parcial,
dmabuf), entrada real (libinput + keymap xkbcommon),
clipboard/DnD em app real, DnD iniciado pelo servidor,
ponte X11 ↔ Wayland, janelas X11 reais e login gráfico no
compositor próprio. A Fase 13 prova o que for provável na
VM, sem rebuildar a ISO (o `.deb` novo não está na ISO
#82 e o upload dele pelo navegador estava bloqueado).

## Decisões

### 1. Rota de prova: VM sem rebuild da ISO

- Boot da ISO #82 (`live-image-amd64.hybrid.iso`,
  1.467.744.256 bytes, SHA256 8548de09…5b6e09) em QEMU
  8.2.2 com `-m 2048 -smp 2 -vga none`, OVMF, `-device
  virtio-gpu-pci`, monitor HMP em socket unix (nunca QMP
  num socket HMP) e screendump para observação.
- O `.deb` novo (`polvo-desktop_0.1.0-1_amd64.deb`,
  7.774.626 bytes, com `polvo-compositor` dentro) vai para
  o guest num disco FAT anexado (`fat.img`, label
  `POLVO13`, via `qemu-xhci` + `usb-storage`) e é instalado
  com `dpkg -i` no guest. Todas as dependências novas do
  `.deb` já estavam na ISO (libgbm1 25.0.7-2, libseat1
  0.9.1-1, libinput10 1.28.1-1, libudev1 257.13-1,
  libwayland-server0 1.23.1-3, xwayland 2:24.1.6-1) —
  nenhum `.deb` extra foi necessário.
- Harness em `docs/evidence/fase13/`: `boot-vm.sh`,
  `hmp.py` (HMP por socket), `type.py` (digitação por
  `sendkey`, 0,12 s/char — 0,05 s/char perdia caracteres
  sob carga), `f13.sh` (subcomandos `install|probe|run|
  foot|foot2|xwayland|status|stop|watch|autotest`). Os logs
  de evidência vão para o FAT e são lidos no host com
  `mtools` após o desligamento (`fatlogs*/`).
- O compositor próprio NUNCA vira padrão no login: a
  sessão é rodada via TTY com o lightdm parado
  (`polvo-compositor --local-session`). O login gráfico
  na sessão do compositor próprio continua não provado.

### 2. O que foi provado (com evidência)

- **Sessão sobe e sai limpa** (3 ciclos reproduzidos):
  socket `wayland-1`, libinput no loop, notificador libseat
  no loop, 1 compositor de saída DRM, XWayland `:0`
  lançado, shell sobre o compositor; saída limpa no
  SIGTERM do `system_powerdown`.
- **Probe real com GPU virtual**: DRM/GBM/EGL/libseat/
  udev/libinput disponíveis em `/dev/dri/card0`
  (virtio-gpu); 1 GPU no seat seat0.
- **Modeset real**: CRTC do conector `card0-Virtual-1`
  com `status: connected` e `enabled: enabled` no sysfs
  em todos os snapshots.
- **Loop saudável**: thread principal em `do_epoll_wait`,
  demais em `futex_wait_queue`/`do_sys_poll`, VmRSS
  ~118–130 MB, 9–10 threads, dmesg limpo — não há
  travamento nem spin; os 65–77% de CPU do QEMU são
  emulação TCG (sem `/dev/kvm` no host).
- **Clientes Wayland reais conectam**: `foot` (2
  instâncias) conecta, enumera os globais e recebe o
  `configure` inicial; fica vivo 4+ minutos; o compositor
  segura os fds dos clientes (35 → 43–56).
- **Janela X11 real roda**: Firefox ESR sob XWayland `:0`
  sobe com processo principal + content processes e fica
  vivo (2 ciclos reproduzidos).
- **`wl-copy` completa o roundtrip** de `set_selection`
  (rc=0 com `timeout 15`).

### 3. O que NÃO foi provado — e por quê

- **Quadro com conteúdo**: o screendump do QEMU congela
  no último quadro do fbcon quando o compositor assume o
  DRM (md5 idêntico entre capturas). É limite de
  observabilidade do harness: o CRTC habilitado prova o
  modeset, não a apresentação. `screendump` com
  dispositivo explícito falha ("Device 'virtio-gpu-pci'
  not found" — o argumento é o id do dispositivo) e
  `info display` não existe no HMP do QEMU 8.2.2. Sem
  logger no servidor nem contador de quadros, não dá para
  afirmar que `present_frame` rodou.
- **Entrada real no cliente**: 3 testes cegos de digitação
  (sendkey com o foot supostamente focado) não produziram
  efeito — não dá para distinguir "foot nunca mapeou (sem
  foco)" de "tecla não chega ao libinput" com a evidência
  atual.
- **Clipboard entre apps reais**: `wl-paste` nunca recebeu
  a seleção (rc=124, timeout de 15 s). Causa identificada
  no código (Smithay 0.7): `SetSelection` é negado em
  silêncio para cliente sem foco de teclado
  (`client_of_object_has_focus`) e a seleção só é oferecida
  ao cliente com foco de data-device (`set_data_device_focus`
  a partir do foco de teclado). `wl-copy`/`wl-paste` são
  clientes sem superfície e sem foco — o wl-copy sai 0
  porque o roundtrip completa, mas a seleção nunca é
  registrada. É o modelo de segurança do protocolo, não
  um bug do compositor; a volta completa continua provada
  só in-process entre clientes focados com toplevel
  (teste `clipboard_selection_reaches_focused_client_and_
  reads_back`, Fase 12).
- **DnD iniciado pelo servidor, ponte X11 ↔ Wayland,
  login gráfico na sessão própria, dmabuf/vsync/dano
  parcial medidos**: não testados (ver STATUS.md,
  "Limite honesto da Fase 13").
- **Hardware real (i3 Ironlake, OpenGL 2.1)**: o
  virtio-gpu prova o caminho DRM/KMS + GBM + EGL
  (llvmpipe no guest, sem aceleração) e o loop; desempenho
  real, sessão longa real e o driver Ironlake de verdade
  continuam só no hardware do usuário.

### 4. Lacunas encontradas (para a próxima fase)

- **O compositor não inicializa logger**: `log::warn!` /
  `log::debug!` (erros de `present_frame`, negação de
  seleção, eventos de superfície) não vão a lugar nenhum.
  Próximo passo: `env_logger` (ou equivalente) no
  `polvo-compositor` + rebuild do `.deb`.
- **Backend Wayland do Firefox não inicia** contra este
  compositor ("Failed to open Wayland display, fallback
  to X11") — causa não investigada; o Firefox só rodou
  via X11.
- **Sem contador de quadros exposto**: não há como
  confirmar apresentação sem olhar a tela; considerar
  expor `frames_queued`/`frames_presented` (ou logar
  `on_vblank`) e/ou captura do scanout via VNC/RFB.
- **Achado lateral**: `polvo-shell` não roda sob o Niri
  na VM (`pgrep -a polvo-shell` vazio em 2 boots, Niri
  subindo por autologin) — pendência para as Fases 2–4,
  não desta fase.

## Consequências

- A Fase 13 está concluída com limite honesto; nenhum
  código mudou (só prova + harness). Build/teste no host
  repetidos: 347 testes, 0 falhados, nas duas toolchains
  (1.100.1 e 1.85.1), clippy e fmt limpos.
- O harness (`boot-vm.sh`, `hmp.py`, `type.py`, `f13.sh`)
  e os logs (`fatlogs/`, `fatlogs3/`–`fatlogs6/`,
  `shot-*.png`) ficam em `docs/evidence/fase13/` para
  reuso nas próximas provas.
- Dois bugs de harness corrigidos durante a fase (não
  afetam o produto): `SUDO="echo live | sudo -S"` em
  variável não cria pipe (a instalação falhava em
  silêncio); `wl-copy` daemonizado segurava o pipe do
  `tee` (o autotest travava no clipboard); logs do FAT em
  append faziam o autotest ler o socket do ciclo anterior
  (`WAYLAND_DISPLAY` com `\n` duplicado — nenhum cliente
  Wayland conectava no ciclo 5). Correções: `SUDO="sudo"`,
  redireção do wl-copy para arquivo, `rm -f /mnt/f13-*`
  no início do `run` + `tail -1` na extração do socket.
- O restart do runtime no meio do ciclo 5 matou a VM e
  apagou QEMU/OVMF/mtools (conforme `AGENTS.md`); o
  replay do sistema segurava o lock do apt com um
  `apt-get update` lento — o QEMU 8.2.2 foi restaurado
  com `dpkg -i` dos `.deb` do cache do apt (pacotes
  SPICE/GUI ficaram sem configurar por falta de deps —
  irrelevantes para `-display none` + virtio-gpu-pci).
