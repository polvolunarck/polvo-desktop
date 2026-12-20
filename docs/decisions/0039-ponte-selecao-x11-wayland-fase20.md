# ADR 0039 — Ponte de seleção X11↔Wayland ausente (Ciclo 7, Fase 20)

Data: 2026-12-10. Estado: aceita (documentação da causa; implementação
adiada para fase futura).

## Contexto

O Ciclo 7 (Fase 20) tentou fechar o item central "tecla no Firefox
com texto visível" pela volta via clipboard: digitar `polvo` no campo
com `autofocus` da página de teste, Ctrl+A/Ctrl+C no Firefox (X11
sob XWayland), lançar o foot3 (Wayland) e colar — o arquivo
`/mnt/firefox-text.txt` deveria conter `polvo`.

Resultado: o arquivo continha `ola` — o conteúdo antigo da seleção
Wayland, definido pelo teste OSC 52 do foot1. Nenhuma `seleção nova`
apareceu no `f20-comp.log` depois do Ctrl+C no Firefox (a única
seleção registrada no ciclo inteiro foi a do OSC 52, 11:22:05).

## Decisão

NÃO implementar a ponte nesta fase. O ciclo provou o que precisava
provar sobre o mecanismo que existe (teclas chegam ao Firefox com
`foco=true`; foco estável 4m11s; clipboard Wayland↔Wayland funciona)
e a causa da volta falhar foi isolada no código, com evidência. A
ponte é trabalho novo (métodos do `XwmHandler` + ligação ao
`DataDeviceState`), fora do escopo da Fase 20, e vai para a próxima
fase com o diagnóstico pronto.

## Evidência (causa raiz, no código)

O Smithay 0.7.0 expõe a ponte no trait `XwmHandler`
(`src/xwayland/xwm/mod.rs`):

- `allow_selection_access(&mut self, xwm, selection) -> bool` —
  padrão retorna **`false`**;
- `new_selection(&mut self, xwm, selection, mime_types)` — padrão
  é no-op;
- `send_selection(...)` — padrão dá `panic!` se
  `allow_selection_access` retornou `true` sem implementação;
- `cleared_selection(...)` — padrão é no-op.

O `impl XwmHandler for ServerState` (`crates/polvo-compositor/
src/server.rs`, linhas 2587+) implementa só janelas
(`new_window`, `map_window_request`, `unmapped_window`,
`destroyed_window`, `configure_*`, `resize/move_request`) —
**nenhum método de seleção**. Logo:

1. o XWayland nem aceita seleções de clientes X11
   (`allow_selection_access` = `false` por padrão);
2. mesmo que aceitasse, `new_selection` (no-op) nunca encaminharia
   a seleção ao `wl_data_device` — o foot3 continuaria lendo a
   seleção Wayland antiga (`ola`).

Isso explica os três fatos do ciclo ao mesmo tempo: (i) nenhuma
`seleção nova` após o Ctrl+C; (ii) `firefox-text.txt = ola`;
(iii) o `SelectionHandler::new_selection` do `ServerState`
(só registra a seleção Wayland) nunca foi chamado pelo caminho X11.

## Consequência para o item (a)

A volta via clipboard **não pode** provar o texto no campo enquanto
a ponte não existir — o teste falharia mesmo que o campo contivesse
`polvo`. O que o ciclo provou sobre (a):

- as 5 teclas `polvo` chegaram ao Firefox com `foco=true`
  (evdev 25/24/38/47/24, 11:28:04; foco no `firefox-esr` id=21
  desde 11:26:10, sem mudança);
- o campo em si nunca foi observado: o screendump do QEMU ficou
  congelado no mesmo quadro (SHA256 idêntico entre `firefox-up.png`
  e `firefox-field.png`, mostrando só o foot1) — o teste visual
  também é inviável neste harness.

Ou seja: tecla-no-Firefox continua NÃO PROVADA, agora com a causa
exata em vez de "falhou sem diagnóstico" (Ciclo 6).

## O que falta implementar (próxima fase)

1. `XwmHandler::allow_selection_access` → `true` (só `Clipboard`;
   `Primary` a decidir);
2. `XwmHandler::new_selection` → criar uma fonte de seleção a
   partir do X11 e oferecê-la ao `DataDeviceState` (o Smithay já
   tem `SelectionSource` para XWayland — ver `xwm/mod.rs:1142`
   `new_selection` / `:1166` `send_selection` do lado do XWM);
3. `XwmHandler::send_selection` → servir leituras de clientes X11
   a partir da seleção Wayland corrente (o `send_selection` do
   `SelectionHandler` hoje registra e não envia nada — ver o
   comentário no topo de `server.rs`);
4. `XwmHandler::cleared_selection` → limpar a oferta correspondente;
5. Teste no host: cliente X11 (via XWayland local, se viável) ou
   teste de unidade do handler + prova na VM com o mesmo roteiro
   do Ciclo 7 (o `firefox-text.txt` deve conter `polvo`).

## Achados laterais do Ciclo 7 (registrados, não corrigidos aqui)

- **Foco sai do Firefox quando um toplevel Wayland novo aparece:**
  11:30:21 `firefox-esr (id=21) -> foot1 (id=1)`, 11:30:28
  `foot1 -> foot3 (id=22)`. O `sticky_focus` (Fase 19) segurou o
  Firefox por 4m11s contra o consumo de buffers, mas não contra a
  chegada de uma janela nova. A decidir: o grude deve valer também
  contra toplevels novos, ou "janela nova toma o foco" é o
  comportamento desejado (WM normal) e o grude vale só contra a
  oscilação por buffer (o que a ADR 0037 prometia).
- **`save-logs` não copiava `login-key-test.txt`:** o arquivo de
  prova do login gráfico não foi preservado em `/mnt/c7/` (a prova
  sobreviveu no `f20-login.log`: `login-key-test: [login-ok]`).
  Corrigido no `f20.sh` (lista do `cp`).
- **Screendump do QEMU congelado:** dois screendumps com ~8 min de
  diferença têm SHA256 idêntico. Sob TCG + virtio-gpu, o screendump
  não é evidência visual — só os arquivos (sinais no FAT) e os logs
  contam.
