# ADR 0036 — O reparo de foco só dispara após a primeira apresentação (Fase 18, Ciclo 5)

- **Data:** 2026-12-10
- **Status:** aceita; implementada; teste de unidade novo; prova na VM pendente (Ciclo 5c)
- **Contexto:** ADR 0035 (Fase 18)

## O que o Ciclo 5 mostrou

O reparo de foco da ADR 0035 (`refresh_keyboard_focus` refoca o
modelo quando a janela focada é X11 e não tem superfície viva)
disparou no momento errado: às 05:17:50 o modelo tinha a janela
X11 do Firefox como focada, a superfície dela ainda nem estava
registrada (`commit ignorado: superfície sem registro no modelo`
na mesma hora; a `superfície associada: janela X11 4194307 ->
janela do modelo 3 classe=firefox-esr` veio no segundo seguinte),
e o reparo moveu o foco do modelo para o foot1. O Firefox só
apresentou o primeiro buffer às 05:18:07 (`commit id=21
papel=Toplevel app=Some("firefox-esr") buffer=novo 1152x720
mapeou=true`) — 17 s depois da criação da janela, sob TCG — e
nada moveu o foco de volta: o `map_window_request` e o
`register_x11_surface` não focam, e o reparo só move o foco
PARA LONGE de janelas X11 sem superfície viva, nunca PARA uma
janela recém-viva. Sem ponteiro funcional na VM (Ciclo 4: zero
eventos de ponteiro; Ciclo 5: o mouse existe — `ImExPS/2 Generic
Explorer Mouse`, `event2` — e o libinput o abre, mas o
`mouse_move`/`mouse_button` do HMP não gerou nenhum evento de
ponteiro/movimento/botão no compositor; só o aviso `libinput
error: event2 ... event processing lagging behind by 3898ms`) e
sem ciclo de foco por tecla no compositor, a tecla no Firefox
ficou sem caminho neste ciclo. O foco ficou no foot1 até o fim.

## Decisão

O reparo só dispara quando a janela X11 focada JÁ apresentou
um quadro alguma vez. Novo campo `SurfaceState.ever_mapped`
(`surface.rs`, marcado em `map()`, nunca limpo) e novo
`x11_window_ever_presented(window_id)` (`server.rs`): verdadeiro
quando alguma superfície registrada para a janela tem
`ever_mapped`. O portão distingue os dois casos observados:

| caso | superfície registrada? | `ever_mapped`? | reparo? |
|---|---|---|---|
| Ciclo 5: janela a chegar (Firefox, antes do 1º quadro) | não (ou registrada, nunca mapeada) | não | NÃO — o foco do modelo fica nela; o seat cai transitoriamente para a janela viva (foot1) e segue para a X11 quando o primeiro quadro chega |
| Ciclo 4: janela morta sem aviso (Firefox, apresentou minutos, depois sem buffer) | sim | sim | SIM — refoca para a janela viva |

## Prova no host

Teste novo `x11_focus_before_first_present_keeps_model_focus`
(`server.rs`): reproduz o Ciclo 5 — janela X11 focada no modelo
sem superfície registrada → `refresh_keyboard_focus()` NÃO
rouba o foco do modelo; quando a superfície chega e apresenta
o primeiro quadro, o seat segue para ela; quando ela morre
depois de ter apresentado (desmapa, caso do Ciclo 4), o reparo
volta a disparar e o foco volta ao foot. O teste FALHA com o
portão desativado (verificado: sem o `ever_mapped`, o foco do
modelo sai da janela X11 no primeiro refresh) e PASSA com ele.

## Números (finais)

- 371 testes aprovados, 0 falhados, nas duas toolchains
  (stable 1.100.1 e Rust 1.85.1); `clippy --workspace
  --all-targets -- -D warnings` limpo; `fmt --check` limpo.
- `.deb` final (com portão + tolerância): 7.971.446 bytes,
  SHA256
  `44c33453d4bd7ba81fecf23e3ee742a7c3c971a794038f96c465a99986082178`
  (polvo-compositor 12.154.824 bytes, KDL com 0 linhas `#`). O
  `.deb` anterior da Fase 18 (só com o portão, 7.969.430 bytes,
  SHA256 `0f52eb85…`) tinha o reparo sem tolerância e foi o
  testado no Ciclo 5c.

## Pendente (atualizado após o Ciclo 5c, 2026-12-10 06:0x -03)

- O portão `ever_mapped` SOZINHO NÃO BASTOU. O Ciclo 5c provou:
  a superfície do Firefox foi associada às 05:52:02, apresentou
  um quadro transitório (~05:52:04 — o foco chegou ao Firefox
  às 05:52:05, então o portão funcionou para a janela a
  chegar, caso do Ciclo 5), o quadro sumiu, e o reparo disparou
  às 05:52:19 — 14 s depois, 2 min ANTES do primeiro quadro
  estável (05:54:14). Um único quadro transitório marcava
  `ever_mapped` para sempre, e o reparo disparava no primeiro
  intervalo sem quadro.
- **Correção (implementada, teste novo, .deb a reconstruir):**
  `ever_mapped` virou `ever_presented` (marcado só no `commit`
  com buffer novo, nunca no `map()`) + `last_presented_at`
  (último buffer anexado) + tolerância `REPAIR_GRACE = 180 s`:
  o reparo só dispara quando a janela X11 já apresentou E está
  há mais de 180 s sem quadro. 180 s cobre o intervalo do
  Ciclo 5c (129 s, 05:52:05 -> 05:54:14) e ainda resgata o
  Ciclo 4 (o usuário digitou ~4 min com o foco preso). Em
  hardware real os quadros vêm a ~60 Hz, então 180 s sem
  quadro é janela morta. Teste novo
  `x11_focus_repair_waits_grace_after_last_present`: FALHA sem
  a tolerância, PASSA com ela (verificado).
- Ciclo 5d na VM com o `.deb` corrigido: PROVADO — o reparo
  NUNCA disparou (0× "sem superfície viva"); o foco do modelo
  ficou no Firefox e o seat voltou a ele repetidamente; key-test,
  OSC 52, clip-test (`ola`, nome certo), focus-test (`focus-ok`)
  e login (`login-ok`) provados; 219 quadros, 0 falhas.
  **Novo achado do 5d (Fase 19):** o SEAT oscila entre o Firefox
  e o foot1 a cada poucos segundos — quando o buffer do Firefox
  é consumido entre quadros, `focused_window_surface()` cai para
  o foot1 e as teclas digitadas no intervalo vão para lá. O
  reparo (modelo) está resolvido; falta o seat grudento. A
  tecla no Firefox com texto visível continua NÃO provada.
- O `clip-test` do Ciclo 5 provou o mecanismo por outro nome:
  `clip-testtttttttt.txt` = `ola\n` (4 bytes) — a colagem
  funcionou; o nome saiu errado por repetição da tecla `t`
  sob TCG na digitação do `cat`. No Ciclo 5c, o clip-test
  NÃO foi provado: o `printf` OSC 52 nunca foi executado
  (a primeira tentativa foi cancelada por mim após o
  screendump mostrar `2222222` — o log de teclas do foot1
  prova que só UM `2` chegou; o screendump é uma vista
  atrasada/misturada do framebuffer sob TCG e NÃO serve para
  verificar texto digitado; a verificação correta é o log de
  teclas do foot), as tentativas seguintes caíram no foot2
  (o foco tinha mudado para ele às 05:43:55) e o autotest
  estourou os 300 s. Lição registrada: verificar o texto
  digitado PELO LOG DE TECLAS, não pelo screendump.
  (No 5d o clip-test foi provado com o nome certo: `ola`.)
- O focus-test do Ciclo 5c NÃO foi provado: o autotest
  estourou os 300 s antes da minha digitação (chegou ao
  foot1 ~40 s tarde) e o arquivo resultante contém `echo`
  (4 bytes) em vez de `focus-ok` — mecanismo não explicado
  (hipótese: artefato do FAT; o volume já tinha o aviso
  "not properly unmounted" no Ciclo 5b). Em compensação, o
  Ciclo 5c PROVOU que o evento de destruição chega no código
  da Fase 18 (`janela destruída: 4194307` às 05:55:59 +
  `superfície destruída: id=21` às 05:56:00) — a ausência
  dele no Ciclo 4 era provavelmente uma lacuna da Fase 17
  (os handlers só ganharam ação/log na Fase 18), o que faz
  do reparo um fallback de último recurso, não o caminho
  principal. (No 5d o focus-test foi provado: `focus-ok`.)
- Login gráfico na sessão do compositor PROVADO no Ciclo 5c
  com o `.deb` Fase 18 (primeira iteração): `login-key-test.txt`
  = `login-ok`, 42 quadros apresentados 0 falhas na sessão.
  (Reprovado no 5d com o `.deb` final: `login-ok`, 42 quadros,
  0 falhas.)
