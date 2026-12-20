# ADR 0037 — Seat grudento: o foco de teclado não oscila entre quadros (Fase 19)

- **Data:** 2026-12-10
- **Status:** aceita; implementada; teste de unidade novo (falha sem o fix, passa com ele); prova na VM pendente (Ciclo 6)
- **Contexto:** Ciclo 5d (Fase 18), `docs/evidence/fase18/DIAGNOSIS.md`

## O que o Ciclo 5d mostrou

O foco do MODELO ficava no Firefox e o reparo nunca disparava
(0×), mas o SEAT oscilava entre o Firefox e o foot1 a cada
poucos segundos, ligado aos commits do Firefox: quando o buffer
do Firefox era consumido entre quadros, o
`focused_window_surface()` caía para o foot1 (a janela viva) e
as teclas digitadas no intervalo iam para lá. No próximo quadro
o seat voltava ao Firefox. É o mesmo problema "morto vs. lento"
do reparo (ADRs 0035/0036), agora no seat: sem superfície viva
neste instante, o resolvedor não distingue "janela entre
quadros" de "janela morta" — e o timer de 16 ms (`sync_focus`)
re-resolve o foco a cada tick, então a oscilação é contínua.

## Decisão

O seat é grudento à janela focada do modelo. Novo campo
`ServerState.sticky_focus: Option<(u64, WlSurface)>` — a última
superfície viva que recebeu o foco de teclado para a janela
focada do modelo, gravada no `refresh_keyboard_focus` (depois do
reparo do modelo, para o grude seguir a janela nova se o reparo
mudou o modelo). O `focused_window_surface()`, antes de cair
para outra janela viva, devolve a superfície grudenta quando:

1. ela pertence à janela focada do modelo;
2. a janela é X11 (`is_x11_window` — ver o escopo abaixo);
3. a superfície ainda existe (`sticky_surface_alive`: registro
   em `surface_ids` com papel toplevel/popup — o `destroyed`
   limpa o registro e o grude expira);
4. a janela não está morta (`focused_window_dead_for_seat`: o
   mesmo critério do reparo do modelo — X11 que apresentou e
   está sem quadro há mais que `REPAIR_GRACE` = 180 s).

Com o grude, o `set_focus` não é chamado no intervalo (o foco
resolvido é o mesmo objeto), então não há churn de
enter/leave — o seat fica parado na superfície X11 até o
próximo quadro.

## Escopo: só janelas X11 — e por quê

A primeira versão do fix grudava para qualquer janela, e o
teste da Fase 18
`focus_falls_back_to_live_toplevel_when_focused_window_dies_silently`
quebrou: ele fixa que, para janelas **Wayland**, o foco cai
imediatamente para outra janela viva quando a superfície da
focada desmapa sem fechar a janela. O conflito é real e foi
resolvido por escopo, não por exceção no teste:

- A oscilação observada é só de janelas X11: o XWayland destrói
  o `wl_buffer` ao liberá-lo e só re-anexa no próximo quadro X
  — segundos depois sob TCG. É o ciclo de vida do buffer do
  XWayland, não do Wayland.
- Para janelas Wayland, a morte sempre chega com aviso
  (`toplevel_destroyed`/`destroyed` tira a janela do modelo),
  e a ADR 0035 fixou o fallback imediato deliberadamente. Não
  há evidência de oscilação Wayland — e o teste da Fase 18 é
  agora o guarda desse comportamento (ele passa com o escopo).
- O mecanismo é genérico (o campo e os helpers não sabem o tipo
  da janela); o portão é uma linha (`is_x11_window`). Se um
  ciclo futuro provar oscilação numa janela Wayland, o escopo
  se estende com evidência — não por palpite.

## Prova no host

Teste novo `seat_stays_on_x11_window_between_frames`
(`server.rs`): reproduz o Ciclo 5d — janela X11 focada com
superfície viva, seat nela; desmapa (o que o
`buffer_destroyed` faz quando o buffer morre); o seat FICA na
superfície X11 (sem enter no foot), o modelo fica na janela
X11, e a tecla digitada no intervalo chega ao cliente; o
próximo quadro (remapa) mantém o seat; a morte de verdade
(desmapa + apresentação envelhecida 200 s) expira o grude e o
seat volta ao foot com o modelo reparado. **FALHA sem o fix**
(verificado: "o seat oscilou para o foot durante o intervalo
sem buffer") **e PASSA com ele.**

## Números

- 372 testes aprovados, 0 falhados (371 + 1 novo), nas duas
  toolchains (stable 1.100.1 e Rust 1.85.1); `clippy --workspace
  --all-targets -- -D warnings` limpo; `fmt --check` limpo
  (ambas).
- `.deb` reconstruído (release 1.85.1): 7.973.176 bytes, SHA256
  `89f2f39efc5fc53db90ab0f22a35d84e01d26fc246e925b93c345bfbaa8d695c`
  (`polvo-compositor` 12.161.856 bytes, conferido no `dpkg-deb -c`); sessão do
  compositor continua NÃO-padrão; KDL com 0 linhas `#`.

## Pendente

- **Ciclo 6 na VM:** re-provar a tecla no Firefox com texto
  visível (com o seat grudento + página renderizada antes de
  digitar; se o screendump continuar congelado, provar pela
  volta via clipboard: digitar no campo, Ctrl+A/Ctrl+C, colar
  no foot1 e ler o arquivo). Também re-provar foco estável,
  clipboard e login gráfico.
- **Corrida do autotest no clip-test** (Ciclos 5/5d): o
  `wait_for_file` aceita o arquivo vazio no instante da
  criação (`cat >` cria vazio, a colagem preenche depois).
  Correção no harness da Fase 19 (`f19.sh`):
  `wait_for_nonempty_file` para o clip-test.
- **ISO nova (build do commit b768427): status NÃO VERIFICADO
  neste assento.** O workflow dispara no push para `main` com
  `config/**` (conferido em `polvo-os/.github/workflows/
  build-iso.yml`), então o commit das 03:46 -03 deve ter
  disparado uma run (build ~8 min); mas sem login `gh` e sem
  navegador neste assento, o resultado não foi verificável
  (a busca não indexa a run; as páginas do commit/release
  trazidas por texto não expõem o status de CI). O agente
  principal precisa conferir (Actions do repo / release
  v0.2-candidate) antes de afirmar que a ISO nova existe. O
  polvo-shell sob o Niri continua pendente de ISO nova.
- GPU Ironlake real, desempenho real, sessão longa real:
  pendentes para o hardware real do usuário (limite honesto
  de sempre). O Firefox continua sendo só aplicativo de teste
  (prova que o compositor roda app real via XWayland); o
  ambiente em si é o polvo-shell + compositor, e o shell
  ainda não renderizou numa sessão gráfica.
