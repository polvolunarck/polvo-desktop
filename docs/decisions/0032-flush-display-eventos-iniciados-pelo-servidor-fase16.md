# ADR 0032 — O servidor nunca dá flush após eventos iniciados por ele

Data: 2026-12-10. Estado: aceito (diagnóstico) / IMPLEMENTADO
(Fase 17, 2026-12-10).

## O que aconteceu

No Ciclo 3, as duas primeiras tentativas de digitação no foot1
apareceram perdidas e depois foram entregues DE UMA VEZ quando o foot2
conectou; o `exit` digitado no foot2 só foi entregue quando o firefox
mapeou. O `key-test.txt` acabou criado (tecla executada: PROVADA), mas
o padrão de entrega em rajadas, sempre coincidindo com tráfego de
outro cliente, denunciou um deadlock: eventos iniciados pelo servidor
(teclas do libinput, frame callbacks do `present_frames`) ficam
enfileirados e nunca chegam ao cliente enquanto nenhum cliente enviar
dados.

## Causa

O único `flush_clients()` do loop de produção fica dentro da fonte do
display (`Generic`, `Interest::READ`, `local_session.rs:126`), que só
dispara quando um **cliente envia dados** ao socket. As outras fontes
do loop não dão flush:

- a fonte do libinput chama `send_key` (que enfileira via
  `keyboard.input()`, 180 linhas `tecla` com `foco=true` no Ciclo 3)
  mas nunca dá flush;
- o timer de 16 ms só chama `sync_focus()` + `present_frames()` (sem
  flush);
- `present_frames` só apresenta quando há dano — e, mesmo quando
  apresenta e enfileira os `wl_callback.done`, não dá flush.

Um cliente quieto, portanto, nunca recebe as teclas nem os callbacks
enfileirados — deadlock com o foot esperando `wl_callback.done` para
redesenhar e comprometer. O flush só acontece quando algum cliente
manda tráfego (foot2 conectando liberou as teclas enfileiradas do
foot1; o mapa do firefox liberou o `exit` enfileirado).

Os testes in-process passam porque o cliente de teste dá flush
síncrono (`test_client.rs:520`) — o bug é invisível na suíte de
testes. Isto explica também o padrão da Fase 15 (só o 1º buffer
produzia quadro: o 1º commit chegou com tráfego do cliente; os
seguintes ficaram presos atrás de callbacks nunca entregues).

## Decisão

Dar `flush_clients()` após processar eventos do libinput e no timer
de 16 ms (após `present_frames`) — correção arquitetural, não
workaround: o servidor é responsável por entregar o que ele mesmo
enfileirou, em vez de depender de tráfego do cliente para isso.

Locais (a confirmar na implementação, Fase 17):

- fonte do libinput (`local_session.rs`): flush após `apply_input`
  de eventos de teclado/ponteiro;
- timer de 16 ms: flush após `sync_focus()` + `present_frames()`.

## Implementação (Fase 17)

- `ServerState::flush_clients()` (novo, `server.rs`): descarrega
  via o `DisplayHandle` guardado no servidor
  (`DisplayHandle::flush_clients`, wayland-server 0.31.14 —
  conferido na fonte vendada: existe no handle, não só no
  `Display`). Erro é `log::warn`, não falha do loop.
- Fonte do libinput (`local_session.rs`): `flush_clients()`
  após processar cada lote de eventos traduzidos
  (`apply_input` + `send_key`/`send_pointer_*`).
- Timer de 16 ms (`local_session.rs`): `flush_clients()` após
  `sync_focus()` + `present_frames()`.
- `TestClient::read_events()` (novo, `test_client.rs`): lê e
  despacha as respostas SEM descarregar os pedidos do cliente
  — o que chegar por ele só chegou porque o SERVIDOR deu flush.

Testes novos (host, sem GPU):

- `server_flush_delivers_key_without_client_flush`
  (`server.rs`): a tecla enviada pelo servidor NÃO chega na
  leitura sem flush do cliente e CHEGA após
  `state.flush_clients()` — prova o método pelo handle.
- `timer_flush_delivers_server_key_without_client_flush`
  (`local_session.rs`): a tecla chega pelo flush do TIMER do
  loop (16 ms), sem nenhum flush do cliente — prova o caminho
  de produção para um cliente quieto.

Total: 366 testes aprovados, 0 falhados (362 da Fase 16 + 4),
nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt limpos.
Prova na VM: Ciclo 4 (Fase 17) — tecla imediata no foot1.

## Consequências

- Teclas e callbacks passam a chegar ao cliente em milissegundos,
  sem depender de outro cliente;
- o foot deixa de travar esperando `done` quando não há dano;
- o custo é um flush por evento de entrada e por tick — desprezível
  frente a um flush por quadro;
- o Ciclo 4 (Fase 17) deve re-provar: tecla imediata no foot1,
  clipboard via `printf` + colar, tecla no firefox.

## Alternativas consideradas

- **Flush só no `present_frames`:** insuficiente — teclas sem dano
  continuariam presas.
- **Flush só na fonte do libinput:** insuficiente — callbacks
  enfileirados por `present_frames` sem entrada continuariam presos.
- **Nada (depender do tráfego do cliente):** rejeitado — é o bug
  atual; qualquer cliente quieto trava.
