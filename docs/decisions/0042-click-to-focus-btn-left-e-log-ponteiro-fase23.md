# ADR 0042 — Click-to-focus exigia o botão do meio; ponteiro sem log

Data: 2026-12-11. Estado: aceito / IMPLEMENTADO (Fase 23,
2026-12-11). Diagnóstico completo em
`docs/evidence/fase23/pointer-diagnosis.md`.

## O que aconteceu

Nos Ciclos 4–9 o click-to-focus nunca moveu o foco na VM e o
`comp.log` tinha zero linhas de ponteiro. A conclusão registada
foi "o rato PS/2 emulado não chega ao libinput sob TCG" (limite
do harness). A Fase 23 reabriu a questão e encontrou **dois bugs
de código** que invalidam essa conclusão:

1. **Botão errado.** `ServerState::apply_input` (Fase 17,
   ADR 0033) só focava com `button: 274`, comentado como
   "esquerdo". Em evdev (`linux/input-event-codes.h`),
   `BTN_LEFT = 0x110 = 272`, `BTN_RIGHT = 0x111 = 273`,
   `BTN_MIDDLE = 0x112 = 274`. O clique esquerdo real nunca
   focava; só o clique do meio focaria. O teste no host
   (`pointer_click_focuses_window_under_cursor`) clicava com o
   mesmo 274 errado e passava — o mesmo padrão do offset de
   keycode do Ciclo 1 da Fase 15 (o mock replicava o erro). O
   `polvo-shell` já tinha os valores certos
   (`BTN_LEFT = 0x110` em `shell.rs`); o compositor divergia.
2. **Ponteiro sem log.** A fonte libinput logava a tecla
   (`libinput: tecla evdev=…`, debug) mas movimento/botão/eixo
   do ponteiro não logavam nada. "Zero eventos de ponteiro no
   comp.log" era, portanto, compatível com eventos a chegar.
   E chegavam: no Ciclo 9 o `f22-foot3.log` tem 3
   `wl_pointer.motion` (posições 112,88 → 246,88 → 478,321) —
   o movimento do rato PS/2 atravessou QEMU → guest → libinput
   → compositor → cliente. O que nunca se viu foi um
   `wl_pointer.button` em cliente nenhum; sem log no
   compositor, não dá para distinguir "o `mouse_button` do HMP
   não gerou evento" de "gerou e foi entregue a outra
   superfície / com o código que o foco ignorava".

## Decisão / implementação

- Constantes evdev nomeadas em `crates/polvo-compositor/src/input.rs`:
  `BTN_LEFT = 0x110`, `BTN_RIGHT = 0x111`, `BTN_MIDDLE = 0x112`
  (exportadas em `lib.rs`), com o histórico do bug no comentário.
- `apply_input` foca com `BTN_LEFT` pressionado e loga o
  resultado em debug (`clique esquerdo em (x,y) foca a janela N`
  / `sem janela sob o cursor`).
- A fonte libinput (`local_session.rs`) loga movimento, botão e
  eixo em debug, no mesmo formato da tecla
  (`libinput: ponteiro …`). O harness já corre com
  `RUST_LOG=…,polvo_compositor=debug`, portanto o Ciclo 10 vê
  cada evento sem mudar o harness.
- Testes atualizados para os códigos reais: o clique do teste
  usa `BTN_LEFT` (272) e o teste afirma ainda que o clique do
  meio (274) **não** foca. Verificado nos dois sentidos: com o
  teste a clicar 272 e o código antigo, o teste FALHA
  (`left: Some(2), right: Some(1)` — foco ficou na 2ª janela);
  com o fix, passa. Os restantes usos de 274 como "esquerdo"
  (input.rs, input_loop.rs, testes de passthrough/popup em
  server.rs) passaram a `BTN_LEFT`.

## Harness (Ciclo 10)

O dispositivo continua a ser o PS/2 padrão do QEMU (o
`boot-vm.sh` não declara nenhum dispositivo de ponteiro; o guest
vê `ImExPS/2 Generic Explorer Mouse` em `event2`). Com um
dispositivo **relativo**, as coordenadas do `mouse_move` do HMP
são deltas, não posições — as "coordenadas absolutas 0–32767"
do Ciclo 9 eram deltas enormes, e o cursor acabava onde o
clamp/aceleração o deixasse, não no centro do foot1. Para o
Ciclo 10, adicionar um dispositivo **absoluto**:

```
-device virtio-tablet-pci
```

(primeira escolha: sem enumerar USB, eixos ABS que o libinput
entrega como `PointerMotionAbsolute`, já traduzido em
`input_loop.rs` para a saída focada). Alternativa, se o guest
não carregar o `virtio_input`: `-device usb-tablet,bus=xhci.0`
(o controlador xhci já existe no `boot-vm.sh` para o FAT).
Antes de clicar, confirmar no guest (`pointer` do harness /
`/proc/bus/input/devices`) que o tablet existe; depois
`mouse_move <x·32767/1279> <y·32767/799>` (saída 1280×800),
`mouse_button 1`, pausa, `mouse_button 0`, e confirmar no
comp.log as três linhas novas (movimento, botão evdev=272,
clique foca a janela N) + a mudança de `foco de teclado`.

## Limite honesto

Click-to-focus continua **não provado na VM** — a prova é o
Ciclo 10 com o `.deb` novo e o tablet. O que está provado no
host: o teste com o código evdev real falha sem o fix e passa
com ele; 383 testes aprovados nas duas toolchains (1.100.1 e
1.85.1), clippy e fmt limpos.
