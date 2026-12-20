# ADR 0041 — Foco foot2 → foot1 na chegada de uma janela X11: comportamento esperado, não bug (Fase 22)

- **Data:** 2026-12-10
- **Status:** aceita; teste novo no host (passa com o código atual, falha com o fallback invertido — verificado nos dois sentidos); nenhuma mudança de comportamento; prova na VM pendente (Ciclo 9)
- **Contexto:** Ciclos 7 e 8, `docs/evidence/fase20/DIAGNOSIS.md` (11:26:05) e `docs/evidence/fase21/c8/DIAGNOSIS.md` (01:55:18) + `docs/evidence/fase21/c8/fat/f21-comp.log` linhas 1709–1737; ADRs 0035, 0037, 0040

## O achado

Nos Ciclos 7 e 8 o foco de teclado saltou da janela em uso
(foot2) para o foot1 no instante em que a janela X11 do
Firefox mapeou — sem janela nova Wayland, sem tecla digitada —
e 3–7 s depois (sob TCG) aterrou no Firefox. Ciclo 8:

```
01:55:18  foco de teclado: id=11 (foot2) -> id=1 (foot1)
01:55:21  foco de teclado: id=1 (foot1) -> firefox-esr (id=21)
```

## Investigação — o mecanismo, passo a passo, com evidência do log

O `f21-comp.log` do Ciclo 8 mostra a sequência completa no
mesmo segundo (01:55:18):

1. `xwayland: janela mapeada: 4194307 classe=firefox-esr ->
   janela do modelo 3` — o `map_window_request`
   (`server.rs`) chama `Compositor::open_window`, que chama
   `Windows::open` (`window.rs`): **a janela nova vira a
   focada do modelo imediatamente**, antes de ter qualquer
   superfície.
2. `xwayland: superfície associada: janela X11 4194307 ->
   janela do modelo 3` — o `register_x11_surface` regista a
   `wl_surface`, mas o commit seguinte é `id=21
   papel=Toplevel app=Some("firefox-esr") buffer=nada`:
   superfície registada **sem buffer** — não está mapeada,
   logo não é focável (`is_focusable_surface` exige
   `record.mapped`).
3. No refresh seguinte (timer de 16 ms → `sync_focus` →
   `refresh_keyboard_focus` → `focused_window_surface`):
   - `live_window_surface(3)` → `None` (sem superfície viva);
   - o grude (`sticky_focus`, ADR 0037) não se aplica: só é
     gravado para janelas X11, o foot2 é Wayland, e o Firefox
     é a primeira janela X11 — ainda não há grude nenhum
     (`sticky_focus == None`, confirmado no teste do host);
   - o fallback devolve a próxima janela viva do workspace,
     **ordenada por id crescente** (`others.sort_unstable()`
     + `find_map`) — o foot1 (id=1) vence o foot2 (id=11).
   O seat move-se foot2 → foot1. É a linha de log das
   01:55:18.
4. Às 01:55:21 chega o primeiro quadro — `commit id=21
   buffer=novo 1152x720 mapeou=true` — e no refresh seguinte
   o `live_window_surface` devolve a superfície do Firefox:
   o seat move-se foot1 → Firefox. É a linha das 01:55:21.

O intervalo de 3 s é o tempo do Firefox sob TCG entre o mapa
X11 e o primeiro buffer Wayland; em hardware real é da ordem
de milissegundos.

## Decisão: comportamento esperado — nenhuma mudança

O salto intermédio é a composição direta de duas decisões já
tomadas e documentadas, nenhuma delas errada:

1. **"Janela nova toma o foco" (ADR 0040):** o modelo foca a
   janela nova no `open_window`, antes do primeiro quadro.
   É o comportamento de um WM normal e é dele que dependem
   todos os ciclos (fluxo lançar→digitar).
2. **Fallback para a próxima janela viva (ADR 0035):** quando
   a janela focada do modelo não tem superfície viva, o seat
   cai para outra janela viva — o guarda do caso "janela
   focada morreu em silêncio" (Ciclo 4). A ordem por id
   crescente é a mesma do `Windows::close` (o foco passa
   para a janela de menor id no mesmo workspace).

**Por que não se "corrige" o salto:**

- Nenhuma tecla se perdeu nos dois ciclos: nada foi digitado
  no intervalo, e o estado final foi sempre o certo (o foco
  aterrou na janela nova).
- A alternativa — adiar a transferência do foco até à
  primeira apresentação, ou preferir a janela anteriormente
  focada enquanto a nova não apresenta — já foi considerada
  e recusada na ADR 0040 ("refinamento possível, não como
  decisão desta fase"): uma janela nova que nunca apresenta
  deixava o seat preso na antiga enquanto o modelo diz outra
  coisa, e o fallback para a próxima janela viva é o guarda
  do caso da janela morta. Nada nos Ciclos 7 e 8 dá evidência
  nova contra essa decisão: o intervalo é transitório e
  auto-corrigido.
- Preferir "a janela anteriormente focada" em vez de "a de
  menor id" no fallback seria uma mudança de comportamento
  com o mesmo custo: no caso da ADR 0040 (toplevel Wayland
  novo a chegar com o Firefox grudento), o seat ficaria no
  Firefox em vez de cair no foot1 — e o teste
  `new_wayland_toplevel_takes_focus_from_sticky_x11_window`
  fixa explicitamente o salto para o foot1. Mudar o fallback
  quebraria essa decisão sem evidência de que está errada.

**Risco residual, declarado:** teclas digitadas exatamente no
intervalo entre o mapa e o primeiro quadro iriam para a
janela viva de menor id (o foot1), não para a janela em uso
(o foot2) nem para a nova. Sob TCG o intervalo foi de 3–7 s;
em hardware real, de milissegundos. É o mesmo risco residual
já aceite na ADR 0040 para o salto transitório.

## Prova no host

Teste novo `x11_window_arrival_focus_passes_through_lowest_id_live_window`
(`server.rs`): replay do Ciclo 8 — foot1, foot2 focado, janela
X11 (Firefox) a chegar sem buffer → modelo foca-a, `sticky_focus`
é `None`, o seat cai no foot1 (não fica no foot2) → primeiro
quadro (mapa + `mark_presented`) → seat no Firefox, modelo
sempre na janela X11. **PASSA com o código atual** e **FALHA
com o fallback invertido** (ordem decrescente — o seat ficava
no foot2; verificado com toggle + restauro por `cp` com SHA256
conferido `01978193…ee46`).

## Números

- 383 testes aprovados, 0 falhados (382 + 1 novo), nas duas
  toolchains (stable 1.100.1 e Rust 1.85.1); `clippy --workspace
  --all-targets -- -D warnings` limpo; `fmt --check` limpo
  (ambas) — ver Ciclo 9 / STATUS Fase 22.
- `.deb` reconstruído (release 1.85.1) — ver STATUS Fase 22.

## Pendente

- **Ciclo 9 na VM:** re-observar o salto na chegada do Firefox
  (esperado: foot2 → foot1 → Firefox, sem perda de teclas) e
  fechar o item central — `polvo` no campo do Firefox, com a
  página recarregada e pintada antes de digitar e/ou F6/Tab
  para levar o foco ao campo.
- GPU Ironlake real, desempenho real, sessão longa real:
  pendentes para o hardware real do usuário (limite honesto
  de sempre). O Firefox continua sendo só aplicativo de teste.
