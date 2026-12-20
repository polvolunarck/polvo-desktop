# ADR 0040 — Ponte de seleção X11↔Wayland + foco contra toplevels novos (Fase 21)

- **Data:** 2026-12-10
- **Status:** aceita; implementada; 7 testes novos (falham sem o fix, passam com ele — verificado nos dois sentidos); prova na VM pendente (Ciclo 8)
- **Contexto:** Ciclo 7 (Fase 20), `docs/evidence/fase20/DIAGNOSIS.md` + ADR 0039

## Tarefa 1 — a ponte de seleção

### O que o Ciclo 7 mostrou

A volta via clipboard (digitar `polvo` no Firefox, Ctrl+A/Ctrl+C,
colar no foot3) devolveu `ola` — o conteúdo antigo da seleção
Wayland. Nenhuma `seleção nova` apareceu no log depois do Ctrl+C.
A ADR 0039 isolou a causa no código: o `impl XwmHandler for
ServerState` não implementava nenhum método de seleção e o padrão
do Smithay 0.7.0 é `allow_selection_access() -> false`.

### Decisão

Implementar a ponte nos dois sentidos, só para o Clipboard:

**X11 → Wayland** (o Ctrl+C do Firefox chega ao foot):

- `XwmHandler::allow_selection_access` → `true` só para
  `SelectionTarget::Clipboard`.
- `XwmHandler::new_selection` → oferece a seleção ao `wl_data_device`
  com `set_data_device_selection(dh, seat, mime_types, xwm)` — o
  `XwmId` vira a `SelectionUserData` (`type SelectionUserData =
  XwmId`), para o `send_selection` saber a que XWM pedir os bytes.
  O conteúdo nunca passa pelo compositor.
- `SelectionHandler::send_selection` → pede os bytes ao dono X com
  `X11Wm::send_selection(Clipboard, mime, fd, loop_handle)`; o
  handle do loop vive no `ServerState` (`set_loop_handle`,
  instalado pela `LocalSession::new`). Sem XWM ou sem handle, o fd
  é solto e o leitor recebe EOF — sem pânico e sem fingir conteúdo.

**Wayland → X11** (o OSC 52 / Ctrl+C do foot chega ao Firefox):

- `SelectionHandler::new_selection` → encaminha os tipos MIME a
  todos os XWMs com `X11Wm::new_selection(Clipboard,
  Some(mime_types))` (e `None` quando a seleção é limpa); o
  XWayland passa a ser o dono do CLIPBOARD no X. O registo
  `xwayland_forwarded_selection` guarda o que foi encaminhado
  (observável no host, onde não há XWM real).
- `XwmHandler::send_selection` → serve a leitura a partir da
  seleção Wayland corrente com
  `request_data_device_client_selection(seat, mime, fd)`; se a
  fonte é um cliente Wayland, o Smithay pede-lhe os bytes no fd.
  Se a seleção corrente é a do próprio X11 (fonte do compositor),
  o pedido falha com EOF — esse caso não devia chegar aqui (o
  XWayland só é dono quando um cliente Wayland definiu a seleção).
- `XwmHandler::cleared_selection` → limpa a oferta com
  `clear_data_device_selection`, MAS só quando a seleção corrente
  ainda é a vinda do X11 (`x11_selection == Some(xwm)`): um
  cliente Wayland pode já a ter substituído (e o XWayland já ser o
  dono no X) — nesse caso, limpar apagava a seleção Wayland (a
  corrida entre o `set_selection` do cliente e o aviso do X).

**Primary — decidido: NÃO ponteado.** O compositor não anuncia
`zwp_primary_selection`, então não há seleção primária Wayland
para oferecer aos clientes X11, nem cliente Wayland para receber
a primária do X11. `allow_selection_access` devolve `false` para
`Primary`; `new_selection`/`cleared_selection`/`send_selection`
do XWM ignoram-na (log `debug`). Se um dia o compositor anunciar
a seleção primária, a ponte estende-se com evidência — não por
palpite.

### Por que não há loop entre os dois sentidos

- Wayland → X11: `SelectionHandler::new_selection` chama
  `xwm.new_selection`, que faz o XWayland dono no X. O aviso
  XFixes seguinte tem `owner == selection.window` (o próprio
  XWayland) e o XWM retorna sem chamar o handler (Smithay 0.7.0,
  `xwm/mod.rs`, `XfixesSelectionNotify`).
- X11 → Wayland: `XwmHandler::new_selection` chama
  `set_data_device_selection`, que NÃO chama
  `SelectionHandler::new_selection` (só o pedido `set_selection`
  de um cliente o faz — `seat_data.rs`).

### Prova no host

7 testes novos (`server.rs`), todos **FALHAM sem a ponte e PASSAM
com ela** (verificado com toggle: ponte desligada por `if false` /
retornos antecipados + `cp` de restauro com SHA256 conferido):

- `xwayland_allow_selection_access_clipboard_only` — `true` para
  Clipboard, `false` para Primary.
- `x11_selection_is_offered_to_wayland_clients` — a seleção do
  X11 vira oferta (`data_offer` + `selection`) no cliente Wayland
  focado, com os MIME types; a leitura sem XWM dá EOF (0 bytes).
- `x11_selection_cleared_withdraws_offer` — a limpeza do X11
  retira a oferta (`selection_offers == [true, false]`).
- `x11_selection_clear_ignored_after_wayland_takes_over` — a
  limpeza atrasada do X NÃO apaga a seleção Wayland que já a
  substituiu (a corrida documentada acima).
- `wayland_selection_is_forwarded_to_xwayland` — a seleção
  Wayland regista-se em `xwayland_forwarded_selection` e a
  limpeza limpa o registo.
- `xwm_send_selection_serves_wayland_selection` — a leitura do
  lado X11 recebe `ola` da fonte Wayland (o `TestClient`
  escreve-o no `send`).
- `new_wayland_toplevel_takes_focus_from_sticky_x11_window` — ver
  a Tarefa 2 abaixo.

Detalhe de teste: o data device tem de chegar ao servidor ANTES
da seleção — o `set_data_device_selection` só oferece aos devices
já registados. Sem um pump entre o `get_data_device` e o
`new_selection`, a oferta não tem destinatário (a primeira versão
dos testes falhou por isto, não pela ponte).

Sem XWayland neste host (sem binário, sem GPU), o transporte de
bytes X11→Wayland (`X11Wm::send_selection`, com `XConvertSelection`
real) NÃO foi provado no host — só o fio até ao
`SelectionHandler::send_selection` (oferta + EOF honesto sem
XWM). A prova de ponta a ponta é o Ciclo 8 na VM (o roteiro do
Ciclo 7: `firefox-text.txt` deve conter `polvo`).

## Tarefa 2 — o grude contra toplevels novos: DECISÃO

### O achado (Ciclo 7, 11:30:21–28)

```
11:30:21  firefox-esr (id=21) -> foot1 (id=1)
11:30:28  foot1 -> foot3 (id=22)
```

O `sticky_focus` (Fase 19, ADR 0037) segurou o Firefox por 4m11s
contra o consumo de buffers, mas não contra a chegada do foot3.
O mecanismo: o `open_window` foca a janela nova no modelo
imediatamente; enquanto ela ainda não tem superfície viva, o
`focused_window_surface` cai para a próxima janela viva (o foot1,
menor id); quando o foot3 mapeia (primeiro buffer), o seat segue
para ele.

### Decisão: "janela nova toma o foco" é o comportamento desejado; o grude vale só contra a oscilação por buffer (o que a ADR 0037 prometia)

**Evidência a favor de "janela nova toma o foco":**

1. O Ciclo 7 terminou com o foco no foot3 e o focus-test passou
   (`focus-ok` digitado no foot3) — a janela nova recebeu o foco
   e o teclado, como o utilizador esperava ao lançá-la.
2. Todos os ciclos dependem do fluxo lançar→digitar: foot2/foot3
   são lançados e digitados logo a seguir, esperando o foco neles.
   Se o grude segurasse o seat na janela anterior, cada lançamento
   novo deixava de receber as teclas — o `key-test`, o `clip-test`
   e o `focus-test` de todos os ciclos quebravam.
3. É o comportamento de um WM normal (GNOME, Niri, etc.): lançar
   uma janela é pedir o foco para ela. Segurar o foco na janela
   antiga enquanto uma janela nova aparece por cima seria o
   utilizador a olhar para o terminal novo e a digitar no Firefox.

**Evidência contra estender o grude:**

- Nenhuma. O salto intermédio (firefox→foot1, 7 s sob TCG) não
  perdeu teclas — nada foi digitado entre as 11:30:21 e as 11:30:28
  — e o estado final foi o certo. Sob hardware real o intervalo é
  de milissegundos.

**O que NÃO se fez (e porquê):** adiar a transferência do foco até
a primeira apresentação da janela nova (manter o seat na janela
antiga durante o intervalo) seria mais suave, mas é uma mudança de
comportamento além da pergunta decidida, com riscos próprios (uma
janela nova que nunca apresenta deixava o seat preso na antiga
enquanto o modelo diz outra coisa; o fallback para a próxima
janela viva é o guarda do caso "janela focada morreu em silêncio"
da Fase 18). Fica registado como refinamento possível, não como
decisão desta fase.

**Implementação:** nenhuma mudança no `sticky_focus` — o portão
`*window_id == focused.id` continua a exigir que o grude só valha
para a janela focada do modelo. O que se implementou foi o teste
que FIXA a decisão (`new_wayland_toplevel_takes_focus_from_sticky_x11_window`,
replay do Ciclo 7: foot1 → Firefox X11 com grude registado →
foot3 sem buffer → seat cai no foot1 → foot3 mapeia → seat no
foot3). Verificação nos dois sentidos: com o grude estendido às
janelas novas (o portão `*window_id == focused.id` removido
temporariamente), o teste FALHA (o seat fica no Firefox); com a
decisão, PASSA.

## Números

- 382 testes aprovados, 0 falhados (375 + 7 novos), nas duas
  toolchains (stable 1.100.1 e Rust 1.85.1); `clippy --workspace
  --all-targets -- -D warnings` limpo; `fmt --check` limpo
  (ambas).
- `.deb` reconstruído (release 1.85.1): 7.989.462 bytes, SHA256
  `ebee760c73fcb82b65c1da249475b13057fbf30e1ab0e76df02a1fa6496411fe`
  (`polvo-compositor` 12.238.544 bytes, conferido no `dpkg-deb -c`);
  sessão do compositor continua NÃO-padrão (a padrão continua a
  ser o Polvo Desktop sobre o Niri); KDL com 0 linhas `#`.

## Pendente

- **Ciclo 8 na VM:** re-provar a tecla no Firefox com texto
  visível pela volta via clipboard (o roteiro do Ciclo 7 — agora
  com a ponte, o `firefox-text.txt` deve conter `polvo`), mais
  key-test, clipboard Wayland↔Wayland, focus-test e login gráfico.
- **Achado lateral do Ciclo 7 não investigado:** foco foot2 →
  foot1 às 11:26:05 sem janela nova (coincide com o primeiro
  quadro do Firefox; possível reavaliação de foco no mapa X11).
- **Flake do harness de testes (pré-existente):** o `cargo test`
  deixa por vezes dois processos órfãos do binário de testes
  (loop calloop, 0% CPU) que seguram o pipe de saída aberto — foi
  o que travou uma corrida 6+ min na Fase 17 e duas corridas
  desta fase (15 min cada, com os testes já terminados em 0,3 s).
  Mitigação: saída para ficheiro + `timeout`, nunca `| tail`.
  Os testes em si passam sempre (382/382); o problema é só o
  plumbing da corrida, não o código.
- GPU Ironlake real, desempenho real, sessão longa real:
  pendentes para o hardware real do usuário (limite honesto de
  sempre). O Firefox continua sendo só aplicativo de teste.
