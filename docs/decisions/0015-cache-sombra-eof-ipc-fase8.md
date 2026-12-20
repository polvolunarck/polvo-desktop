# ADR 0015 — Cache de sprites de sombra e eventos no EOF do IPC

Data: 2026-12-08 (Fase 8).
Status: aceito.

## Contexto

1. O gargalo do backend por software era o box blur das sombras
   (Fase 3: grade 27,9 ms/quadro, ~70% do tempo). A grade tem 24
   cartões idênticos — o mesmo blur era refeito 24× por quadro.
2. O teste de reconexão do IPC (Fase 8) mostrou que, no EOF, o
   `poll_events` descartava eventos já lidos mas ainda não
   parseados em `pending`: um evento que chegasse junto com o
   fechamento da conexão se perdia.

## Decisão

### Cache de sprites de sombra (`polvo-renderer-software`)

- Chave: `(largura, altura, raio, blur)` da forma, em px físicos.
  Cor e posição não entram na chave (cor aplicada na composição;
  posição só desloca o destino).
- Cap de 8 sprites (LRU) e só sprites de até 256 KiB de alfa;
  sombras maiores seguem o caminho antigo (re-blur por quadro).
- Efeito medido (mesmo host, release): grade 29,1 → 11,9 ms
  (−59%), estresse 22,4 → 11,6–12,0 ms (−47%), 0 alocações por
  quadro no caso comum. Pior caso (24 formas distintas): tempo
  igual ao antigo (27,3 ms), com 24 alocações/quadro de churn —
  documentado em `docs/benchmarks/fase8.md`.
- Alternativas descartadas: reduzir os passes do blur (perde
  qualidade sem necessidade, agora que o blur é pago 1× por
  forma); pré-renderizar no `Scene` (o renderer não sabe quais
  formas se repetem entre quadros — o cache no backend sabe).

### `poll_events` devolve eventos no EOF (`polvo-ipc`)

- Se o EOF (ou erro de leitura) chegar com eventos já lidos em
  `pending`, eles são parseados e devolvidos na mesma chamada e
  a conexão é marcada como caída. Sem eventos pendentes, o erro
  é devolvido como antes.
- Novo contrato: o chamador **deve** verificar `is_connected()`
  após um `Ok`, porque `Ok` com eventos pode vir com a conexão
  já morta. O `tick` do shell faz isso (Fase 8); sem a checagem,
  o painel seguiria mostrando "conectado" sem nunca reconectar.
- O Niri reenvia o estado completo ao reconectar, então o estado
  do shell se recupera mesmo que um evento transiente se perca.

## Consequências

- O backend por software passa a ~84 fps na grade neste host
  (era ~34 fps). No GLES nada muda (a sombra lá já era
  aproximação por camadas).
- O cache é específico do backend por software; nenhum outro
  backend ou crate muda por ele.
- O contrato do `poll_events` muda de "Ok = conexão viva" para
  "Ok = eventos (verificar `is_connected()`)". Só há um
  chamador (`Shell::tick`), já atualizado e coberto por teste
  (`shell_tick_marks_ipc_dead_when_server_drops`).
