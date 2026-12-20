# 0025 — Instrumentação do compositor próprio: logger e contador de quadros (Fase 14)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 13 provou o compositor próprio até onde a observação
permitia (sessão sobe, probe, modeset, clientes conectam,
Firefox sob XWayland), mas deixou os três itens centrais sem
prova por falta de observabilidade, não por falta de código:

- **Quadro com conteúdo**: o screendump do QEMU congela no
  último quadro do fbcon quando o compositor assume o DRM
  (md5 idêntico entre capturas). Sem logger nem contador, não
  dava para afirmar que `present_frame` rodou.
- **Tecla em cliente real**: 3 testes cegos sem efeito — sem
  log de foco nem de tecla, impossível distinguir "foot nunca
  mapeou", "foot sem foco" e "tecla não chegou ao libinput".
- **Clipboard entre apps reais**: `wl-paste` nunca recebeu a
  seleção (timeout 15 s) — a causa foi identificada no código
  (gate de foco do Smithay), mas sem log de seleção não havia
  confirmação ao vivo.

Ver ADR 0024, seção 4 ("Lacunas encontradas").

## Decisões

### 1. Logger no binário (`polvo_core::init_logging`)

- `polvo-compositor` chama `polvo_core::init_logging()` antes
  de tudo em `main()` (o mesmo inicializador do
  `polvo-shell`, filtro padrão `info`, `RUST_LOG` para
  sobrescrever). Sem isto, os `log::warn!`/`log::debug!` do
  servidor, do Smithay e do loop não iam a lugar nenhum.
- Na VM, o guest roda com `RUST_LOG=info,polvo_compositor=debug`:
  `info` geral (inclui os logs do Smithay: socket, seat,
  keymap) + `debug` só do nosso crate (tecla, foco, vblank,
  seleção). `debug` global seria spam a 60 Hz.
- O stderr do compositor vai para o FAT (`f14-comp.log`), como
  na Fase 13 — é o canal de evidência.

### 2. Contador de quadros (`frame_stats.rs`)

- Novo módulo puro e testável sem GPU: `FrameStats`
  (`queued`, `presented`, `vblanks`, `damage_rects`,
  `empty_frames`, `failed_frames`,
  `last_present_unix_ms`, `last_vblank_unix_ms`) com
  `record_queued(damage_rects)` / `record_presented` /
  `record_vblank` / `record_empty` / `record_failed`,
  `summary()` de uma linha e `format()` em `chave=valor`.
- `ServerState` guarda o `FrameStats` e o caminho do arquivo
  (`stats_path()`): `$XDG_RUNTIME_DIR/
  polvo-compositor-frames.txt`, ou
  `/tmp/polvo-compositor-frames.txt` sem `XDG_RUNTIME_DIR`.
  O arquivo é reescrito (temporário + rename, atômico) a cada
  quadro enfileirado/vazio/falho e a cada vblank, e uma vez no
  início da sessão (zeros) — para quem lê de fora não confundir
  "sem arquivo" com "sem quadros".
- O log recebe o resumo (`info`) a cada 60 quadros
  enfileirados, não a cada quadro (a 60 Hz seria spam); o
  arquivo tem o valor exato a qualquer instante.
- `on_vblank` só conta `presented` quando o
  `frame_presented()` tem sucesso (o `frame_submitted` pode
  falhar mesmo com quadro enfileirado — contar então seria
  mentir).

### 3. O que o contador prova (e o que não prova)

- `queued > 0` prova que `present_frame` renderizou e
  enfileirou um quadro com dano (elementos reais das
  superfícies, não só `clear`).
- `presented > 0` prova que o CRTC varreu o quadro: o vblank
  só chega no evento de page-flip do DRM — isto é, o conteúdo
  chegou ao scanout. É a prova do quadro com conteúdo que a
  Fase 13 não tinha.
- NÃO prova cor nem conteúdo por pixel (isso exigiria ler o
  framebuffer ou o scanout via VNC/RFB — não tentado nesta
  fase) nem taxa de quadros (só totais, sem janela de tempo).

### 4. Logs de foco e tecla (para a prova de entrada)

- `refresh_keyboard_focus` registra (`info`) cada MUDANÇA de
  foco de teclado (de → para, por app_id quando conhecido):
  sem foco, a tecla é descartada pelo Smithay em silêncio —
  o log separa "sem foco" de "tecla perdida".
- `send_key` registra (`debug`) cada tecla com o foco
  (`foco=true/false`); o callback do libinput registra
  (`debug`) a origem (`libinput: tecla evdev=...`).
- `new_selection` já registrava (`debug`) a seleção nova — com
  o logger ligado, a volta do clipboard aparece no log.

### 5. Rota de prova na VM (mesma da Fase 13)

- ISO #82 + `.deb` novo por disco FAT (`POLVO14`), sem rebuild
  da ISO. Harness em `docs/evidence/fase14/` (`boot-vm.sh`,
  `hmp.py`, `type.py`, `key.py`, `f14.sh`), adaptado da Fase 13.
- Coordenação por arquivos de sinal no FAT (não por tempos
  fixos): `foot1` → `key-test.txt` (host digita o marcador no
  foot1) → `foot2` → `foot2-ready.txt` → `clip-test.txt`
  (host cola no foot2 com Ctrl+Shift+V) → Firefox.
- Marcador de tecla: `echo "F14-KEY $WAYLAND_DISPLAY" >
  /mnt/key-test.txt` — o conteúdo distingue quem recebeu a
  tecla: `F14-KEY wayland-1` = o foot (que tem
  `WAYLAND_DISPLAY`); `F14-KEY ` vazio = o shell do tty;
  sem arquivo = ninguém recebeu.
- Clipboard entre clientes reais via OSC 52 (o foot define a
  seleção como cliente focado, sem mouse): o host digita no
  foot1 `printf '\033]52;c;<base64>\a'` com o comando
  `echo F14-CLIP-OK > /mnt/clip-test.txt`; no foot2 (foco
  após abrir), Ctrl+Shift+V + Enter executam o comando
  colado. O log de seleção (`seleção nova`) discrimina
  "foot não definiu" de "colar não entregou".

## Consequências

- `polvo-compositor` passa a depender só de `polvo-core`
  (que já trazia `env_logger` 0.11 no `Cargo.lock`) — nenhuma
  dependência nova, nenhum pin novo; `calloop` 0.14.4,
  `encoding_rs` 0.8.35 e Smithay `=0.7.0` intactos.
- Testes novos: 4 no `frame_stats` (contagem, resumo/formato,
  escrita atômica, caminho) + 1 no `server` (zeros sem GPU,
  caminho presente). Workspace: 347 → 352 testes.
- A 1ª geração (shell sobre Niri) não muda: o logger do
  `polvo-shell` já existia; nada aqui toca o Niri, a sessão
  padrão ou o empacotamento (só o binário cresce com a
  instrumentação — `.deb` 7.774.626 → 7.925.650 bytes).
- O que continua sem prova nesta fase: DnD iniciado pelo
  servidor (não implementado — `ServerDndGrabHandler` vazio),
  ponte X11 ↔ Wayland de seleções (não implementado — sem
  código de ponte entre a seleção X11 do XWayland e a
  `wl_data_device`), desempenho real e GPU Ironlake real
  (só no hardware do usuário).

## Limite honesto

- O contador prova apresentação (enqueue + page-flip), não
  pixels: se o `render_frame` compuser o quadro errado
  (ex.: só o fundo), o contador sobe do mesmo jeito. A
  checagem de conteúdo por pixel continua pendente de leitura
  do framebuffer/scanout.
- O teste de tecla depende do VT ativo ser o da sessão do
  compositor: se a sessão pausar (troca de VT), as teclas vão
  para o console — o marcador `F14-KEY` (com/sem
  `WAYLAND_DISPLAY`) é o que distingue os dois casos.
- O teste de clipboard via OSC 52 depende do foot honrar o
  OSC 52 (o foot documenta suporte, mas não foi provado
  contra este compositor): se o log não mostrar `seleção
  nova`, o resultado é "foot não definiu a seleção", não
  "clipboard quebrado".
