# 0021 — Feature `xwayland` do Smithay e o pin `encoding_rs =0.8.35` (Fase 11)

Data: 2026-12-09. Estado: aceito.

## Contexto

A Fase 11 habilita a feature `xwayland` do Smithay 0.7.0
(`XWayland::spawn` + `XwmHandler`) para janelas X11 no
compositor próprio. A feature puxa dependências novas
(`x11rb`, `encoding_rs`, entre outras) e a tarefa exige
justificativa em ADR se subir o MSRV — e NÃO habilitar se o
MSRV subir acima de 1.85.1 (o Rust do Debian 13).

## Decisão

Habilitar a feature, com pin de versão no `Cargo.lock`.

### O bloqueio encontrado e a alternativa

A feature `xwayland` puxa `encoding_rs` sem versão fixada;
o resolver pegou **0.8.44, edition 2024, rust-version 1.88 >
1.85.1** — bloquearia o build no Debian 13. A alternativa
verificada foi **encoding_rs 0.8.35** (edition 2018,
rust-version 1.36), conferido baixando o `.crate` de
`static.crates.io` e lendo seu `Cargo.toml`. O Smithay exige
`encoding_rs = "0.8.33"` (>= 0.8.33, < 0.9), logo 0.8.35
satisfaz.

Aplicado `cargo update -p encoding_rs --precise 0.8.35`
(pin no `Cargo.lock`, mesmo padrão do pin calloop 0.14.4 da
Fase 10; também removeu `multiversion_no_op` e `simdutf8`,
deps da 0.8.44). Verificado: `cargo +1.85.1 check -p
polvo-compositor --all-targets` passou com a feature
habilitada. O MSRV 1.85.1 está preservado.

**O pin deve ser mantido**: se o resolver subir o
`encoding_rs` de novo (ex.: `cargo update` sem `--precise`),
o build 1.85.1 quebra. O `Cargo.toml` do workspace marca a
feature com comentário apontando para esta ADR.

### O que foi integrado

- `XWaylandIntegration` (`xwayland.rs`): máquina de estados
  (`Unavailable` / `Starting` / `Ready` / `Failed` / `Disabled`)
  + `spawn(&DisplayHandle)` (`pick_display` + `XWayland::spawn`,
  stdio nulo) + `mark_ready` (só de `Starting` com o mesmo
  display) + `mark_failed`.
- `ServerState` implementa `XwmHandler`: janelas X11 novas
  ficam pendentes até o mapa; no mapa, abrem janela no modelo
  (classe + título); override-redirect mapeia como flutuante;
  desmapa/destruição fecham a janela no modelo; `configure_request`
  concede o pedido com a geometria atual (sem modelar geometria
  no `CompositorWindow`); mover/redimensionar interativo é no-op
  (precisa de grab do ponteiro).
- `XWaylandShellHandler::surface_associated` registra a
  `wl_surface` da janela X11 no modelo.
- `LocalSession::try_spawn_xwayland`: lança o XWayland sobre o
  display servidor, insere a instância no loop e, no `Ready`,
  cria o `X11Wm` (`X11Wm::start_wm`) e o guarda no servidor.
- Testes de estado: spawn falha limpo sem binário (`NotFound`,
  estado `Unavailable`); `Ready` só de `Starting` com o mesmo
  display; a sessão sem binário segue funcionando.

## Consequências

- Dependências novas no lock: `x11rb 0.13.2`, `scopeguard
  1.2.0`, `encoding_rs 0.8.35` (pin).
- Sem o binário `Xwayland` neste host, o estado é
  `Unavailable` e nada é lançado (falha limpa).

## O que falta (só no alvo)

- O pacote `xwayland` no Trixie (o binário precisa existir
  na imagem do Polvo OS para o spawn funcionar).
- Geometria de janelas X11 no modelo (o `CompositorWindow`
  não tem geometria; `configure_notify` hoje não atualiza nada).
- Clipboard X11 ↔ Wayland.
- Execução real: nenhuma janela X11 real foi mapeada nesta
  fase — só no alvo (ISO/hardware real).
