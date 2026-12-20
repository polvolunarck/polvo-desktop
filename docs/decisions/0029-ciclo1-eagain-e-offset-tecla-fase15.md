# ADR 0029 — Ciclo 1 da Fase 15: EAGAIN na 2ª abertura do DRM e offset duplo +8 na tecla

Data: 2026-12-09. Contexto: Fase 15, Ciclo 1 de VM (ISO #82, virtio-gpu
sem virgl, TCG). Evidência: `docs/evidence/fase15/c1/DIAGNOSIS.md`.

## Decisão 1 — um único fd do DRM por GPU, compartilhado (EAGAIN)

### O que aconteceu

O VT gráfico foi assumido (`VT: modo gráfico assumido no VT 2`) e a
1ª abertura via `TakeDevice` (`/dev/dri/card0`, para o EGL) funcionou.
A 2ª abertura do mesmo nó, 5 s depois (para o `DrmCompositor`),
falhou com EAGAIN:

```
sessão: abrir /dev/dri/card0: Failed to open device: Resource temporarily unavailable (os error 11)
```

O modo de falha mudou em relação à Fase 14 ("Unable to become drm
master" + "Permission denied"): o VT gráfico + TakeDevice tirou o
bloqueio de master/permissão, e o bloqueio passou a ser a segunda
abertura concorrente do mesmo nó pela mesma sessão, com o fd da 1ª
abertura ainda aberto no backend EGL.

### Decisão

Abrir `/dev/dri/card0` **uma só vez** via sessão (`open_drm_via_session`)
em `init_graphics_with_session` e **clonar o fd** (`OwnedFd::try_clone`,
`dup` — mesma descrição de arquivo aberto) para o EGL e para cada
`DrmCompositor` (`try_create_from_fd`). É o padrão do anvil/Smithay:
um `DrmDeviceFd` por GPU, clonado para GBM/EGL/DRM.

Consequências:
- `init_egl_via_session` foi removido: ele abria um segundo fd e era
  o caminho que produzia o EAGAIN. A abertura única vive em
  `init_graphics_with_session`.
- `try_create_via_session` (abrir via sessão dentro do compositor de
  saída) foi mantido como variante standalone, com teste; o caminho
  da sessão local usa `try_create_from_fd`.
- O `probe_drm` (abertura direta, curta, para sondar) não muda: ele
  fecha o fd antes do caminho da sessão.

### Alternativas descartadas

- **Retry da 2ª abertura**: mascararia o problema; duas descrições
  de arquivo aberto disputariam o master.
- **Fechar o fd do EGL antes de criar o DrmCompositor**: o EGL
  precisa do fd vivo (o `GbmDevice` o detém); fechar quebraria o
  renderer.

## Decisão 2 — normalizar o keycode na borda (offset duplo +8)

### O que aconteceu

As teclas chegavam ao compositor (`libinput: tecla`, `foco=true`,
`send_keymap` ao `wl_surface@3` do foot), mas o foot não executava
nada digitado. A decodificação dos eventos do log provou a causa:
o comando `cat /run/user/1000/polvo-compositor-frames.txt` chegou
como 54, 38, 28, 65, 61, … — **cada código é exatamente evdev+8**.

Cadeia do bug:

1. `smithay::backend::libinput`, `KeyboardKeyEvent::key_code()`,
   retorna `(self.key() + 8).into()` — o `key_code()` do Smithay
   **já é o keycode xkb (evdev+8)**.
2. `translate_input_event` repassava `event.key_code()` como `code`
   sem converter. O modelo (`InputState`, `KEY_LEFTCTRL=29` etc.)
   espera evdev puro — os modificadores também nunca registrariam
   (Shift chegava como 50, não 42).
3. `send_key` faz `Keycode::new(code + 8)` — somava 8 de novo
   (evdev+16); o Smithay põe `raw()-8` no fio → o cliente recebia
   **evdev+8** ('c' virava RSHIFT=54, Enter virava J=36).

Por que os testes não pegaram: o mock `FakeEvent::key_code()`
devolvia o evdev cru (`Keycode::new(self.code)`), sem o +8 — o mock
**não replicava** o backend real. O teste `send_key(30, …)` direto
passava porque chamava `send_key` com evdev cru; o caminho real
(libinput → translate → send_key) nunca foi exercitado com o +8.

### Decisão

Normalizar **na borda**, em `translate_input_event`:
`event.key_code().raw()` (xkb) menos 8 → evdev puro. O modelo
inteiro (`CompositorInputEvent::Key.code`, `InputState`, modificadores)
permanece em evdev puro, como documentado em `input.rs`, e o
`send_key` mantém o `+8` (evdev → xkb `Keycode`).

O mock `FakeEvent::key_code()` passa a somar 8, como o backend real
— o teste `keyboard_keycode_and_state_translate` passa então a
provar a normalização (mock entrega 38, modelo recebe 30).

### Lição

Mock de backend tem de replicar a convenção do backend real
(aqui: `key_code()` = xkb, não evdev). Um mock que "simplifica" a
convenção esconde o bug exatamente no ponto que o teste deveria
cobrir.

## O que o Ciclo 1 provou e o que ficou para o Ciclo 2

Provado no Ciclo 1: VT gráfico assumido; TakeDevice abre o DRM;
libinput entrega dispositivos e teclas; foco de teclado chega ao
foot; `send_keymap` ao cliente focado. Não provado: DrmCompositor
(0 ativo de 1, presented=0, failed_frames 19.609), tecla executada
no foot, clipboard, login gráfico, Firefox sob XWayland. O Ciclo 2
aplica as duas decisões acima e repete a prova.
