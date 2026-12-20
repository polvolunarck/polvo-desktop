# ADR 0033 — Janela X11 não recebe foco de teclado

Data: 2026-12-10. Estado: aceito (diagnóstico) / IMPLEMENTADO
(Fase 17, 2026-12-10).

## O que aconteceu

No Ciclo 3, quando a janela do firefox (X11 via XWayland) mapeou
(02:16:04 UTC), o modelo focou nela, mas o foco de teclado foi para
"nenhum" e ficou lá:

```
foco de teclado: superfície sem app_id -> nenhum
tecla evdev=28 Released foco=false
```

As teclas digitadas depois foram descartadas — o Enter do comando
`foot` nunca chegou ao foot1 (o `foot` ficou digitado no prompt sem
executar, por isso o foot3 nunca nasceu). O clique do ponteiro na aba
do firefox também não surtiu efeito: o botão do ponteiro não muda o
foco do modelo (`apply_input` só atualiza o estado do ponteiro), e o
clique ficou enfileirado sem flush (ADR 0032).

## Causa

`refresh_keyboard_focus()` sincroniza o teclado com
`focused_window_surface()`, que procura a `wl_surface` da janela
focada do modelo em `window_ids`. Janelas X11 não têm `wl_surface`
registrada ali — o `focused_window_surface()` devolve `None` e o
teclado fica sem foco. O modelo foca a janela X11 (correto — ela é a
janela ativa), mas o servidor não tem superfície de teclado para ela.

## Decisão

Mapear a janela X11 focada do modelo para uma superfície de teclado
no `refresh_keyboard_focus` — ou seja, resolver o foco a partir do
modelo (que conhece a janela X11) e não só de `window_ids`. A forma
exata depende de como o Smithay 0.7.0 expõe a superfície da janela
X11 (o `X11Wm`/`X11Surface` tem uma `wl_surface` associada via
`xwayland-shell` ou via `wl_surface` do XWayland): na implementação
(Fase 17), verificar a API e registrar a superfície no mesmo lugar
onde as janelas Wayland entram em `window_ids`, ou tratar o caso X11
explicitamente em `focused_window_surface()`.

## Implementação (Fase 17)

Verificado na fonte do Smithay 0.7.0
(`xwayland/xwm/mod.rs`, `xwm/surface.rs`): a `wl_surface` da
janela X11 chega pela `XWaylandShellHandler::surface_associated`
(e o `X11Surface::wl_surface()` a expõe — `None` no desmapa,
quando o XWM solta a referência); o mapa (`map_window_request`)
pode correr antes da associação da superfície. A correção
registra a superfície no MESMO lugar onde as janelas Wayland
entram em `window_ids` (`new_toplevel`):

- `register_x11_surface()` (novo, `server.rs`): insere a
  superfície em `surface_ids` (papel `Toplevel`, com a classe
  X11 como app_id — só se ainda não estiver lá) e em
  `window_ids` apontando para a janela do modelo. Idempotente:
  numa re-associação (remapa com a mesma superfície) o
  registro é mantido e só o `window_ids` aponta para a janela
  nova. Efeito colateral positivo: a `position_surface`
  (papel `Toplevel`) e o `set_window_geometry_for_x11` passam
  a achar a superfície da janela X11.
- `surface_associated`: chama o helper (em vez de só
  `surface_ids`, como antes).
- `map_window_request`: se a `wl_surface` já existir
  (`window.wl_surface()`), registra já aqui — cobre a ordem
  superfície-antes-do-mapa.
- `unmapped_window` / `destroyed_window`: ao fechar a janela
  do modelo, nenhuma entrada de `window_ids` pode apontar
  para ela (`retain`) — senão o foco iria para uma janela
  morta. O registro de superfície fica para o `destroyed`
  (que limpa quando o cliente destrói a `wl_surface`).
- Clique foca o modelo (`ServerState::apply_input`): o botão
  esquerdo (274, pressionar) foca a janela sob o ponteiro
  (`surface_at` + `focus_window`); o foco de teclado do seat
  segue no próximo `sync_focus` (timer de 16 ms). Sem
  superfície sob o cursor, o foco não muda (clique no vazio
  não desfoca).

Testes novos (host, sem GPU — o XWayland real não existe
neste host; o mapa X11 é simulado no nível do modelo):

- `x11_surface_in_window_ids_gets_keyboard_focus`
  (`server.rs`): sem o registro o foco é "nenhum"; com o
  registro o seat foca a superfície X11 e a tecla chega ao
  cliente dela.
- `pointer_click_focuses_window_under_cursor` (`server.rs`):
  o clique move o foco do modelo para a janela sob o ponteiro
  e o seat segue no `sync_focus`.

Total: 366 testes aprovados, 0 falhados (362 da Fase 16 + 4),
nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt limpos.
Prova na VM: Ciclo 4 (Fase 17) — tecla no firefox e troca de
foco Wayland ↔ X11.

## Consequências

- Teclas passam a chegar ao firefox (X11) quando ele é a janela ativa;
- o foco deixa de ir para "nenhum" ao abrir uma janela X11;
- o Ciclo 4 deve provar: tecla no firefox (ex.: digitar na barra de
  endereço) e troca de foco Wayland ↔ X11.

## O que NÃO muda

- O foco do modelo continua sendo a janela ativa (Wayland ou X11);
- o MOVER do ponteiro continua sem mudar o foco do modelo —
  só o CLIQUE (botão esquerdo, pressionar) foca a janela sob
  o cursor. "Foco segue o mouse" (sem clique) continua fora
  do padrão do Polvo Desktop.
