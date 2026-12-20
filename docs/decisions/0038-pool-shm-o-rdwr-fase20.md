# ADR 0038 — O pool shm do polvo-shell abria o arquivo só-escrita (Fase 20)

- **Data:** 2026-12-10
- **Status:** aceita; implementada; dois testes novos (falham sem o fix, passam com ele); prova na VM pendente (Ciclo 7)
- **Contexto:** Ciclo 6 (Fase 19), `docs/evidence/fase19/c6/DIAGNOSIS.md`

## O que o Ciclo 6 mostrou

O polvo-shell manual, rodando contra o compositor da sessão de
login, chegou mais longe do que nunca numa sessão gráfica
(`Polvo Desktop 0.1.0 — painel 1280x32 + dock, saída 1280x800`)
e morreu no primeiro quadro de software:

```
wl_shm#6: error 2: Failed to mmap fd 62
Protocol error 2 on object wl_shm@6
polvo-shell não iniciou: compositor fechou a conexão do painel
```

O shell nunca tinha apresentado um quadro de software numa
sessão gráfica — o caminho GLES falhava no guest (llvmpipe sem
EGL válido) e o fallback shm morria aí.

## Causa raiz (provada no host, não é limite do ambiente)

O `present_shm` (`crates/polvo-wayland/src/lib.rs`) criava o
arquivo do pool com `std::fs::File::create`, que abre o arquivo
**só-escrita (`O_WRONLY`)**. O compositor (Smithay 0.7.0,
`wayland/shm/pool.rs`) mapeia o pool com
`mmap(NULL, size, PROT_READ|PROT_WRITE, MAP_SHARED, fd, 0)` —
e um fd `O_WRONLY` não aceita `PROT_READ`: o `mmap` falha com
**EACCES** e o Smithay posta `wl_shm::Error::InvalidFd`
("Failed to mmap fd ..."), o que fecha a conexão do cliente
(erro de protocolo fatal).

Prova, em três experimentos no host:

1. **O arquivo, isolado:** um teste que cria o arquivo
   exatamente como o `present_shm` fazia e chama `mmap` com as
   flags do Smithay falha com `Permission denied (os error 13)`.
   O mesmo arquivo aberto `O_RDWR` mapeia sem erro.
2. **O caminho completo, no host:** o teste de integração
   `real_client_present_shm_maps_layer_surface`
   (`local_session.rs`) roda o `polvo_wayland::Client` real
   contra a `LocalSession` real, pelo socket de escuta — sem o
   fix ele falha com o erro idêntico do guest
   (`Protocol error 2 on object wl_shm@6`); com o fix, o painel
   mapeia no servidor com o buffer.
3. **Hipótese descartada (fd fechado antes do flush):** o
   `present_shm` antigo também soltava o fd do pool antes do
   `flush()`, e o comentário do `shm_buffer` no `test_client.rs`
   documenta que o backend guarda o número cru até o envio. Um
   experimento com socketpair (servidor falso lendo os fds com
   `recvmsg`/`SCM_RIGHTS`) mostrou que o backend `system`
   (libwayland) **preserva** o fd: mesmo fechando o pool e
   reusando o número com um decoy antes do flush, o servidor
   recebe o arquivo do pool, não o decoy. A vida do fd não era
   a causa — mas o `present_shm` passa a segurá-lo até depois
   do flush mesmo assim (é o requisito documentado; outro
   backend pode não preservar).
4. **Ambiente descartado:** o `/tmp` do guest é tmpfs
   (`live-boot/9990-fstab.sh`: `tmpfs /tmp tmpfs nosuid,nodev`)
   e o `mmap` em tmpfs funciona — o mesmo teste passa no host,
   cujo `/tmp` também é tmpfs. O `memfd` do cliente de teste
   funciona porque `memfd_create` devolve fd `O_RDWR` — é a
   mesma diferença, não o tipo de arquivo.

## Decisão

- O arquivo do pool abre **leitura+escrita** (`OpenOptions`
  com `.read(true).write(true)`, em `create_pool_file`, função
  extraída do `present_shm` para o teste unitário exercitar o
  caminho real).
- O fd do pool vive até depois do `flush()` (`drop(fd)` só
  após o envio) — endurecimento no mesmo lugar, não a causa.
- Nada muda no compositor: o Smithay estava certo em rejeitar
  o fd (o protocolo exige um fd mapeável).

## Prova no host

- `present_shm_file_mmaps_with_smithay_flags`
  (`polvo-wayland`): **FALHA sem o fix** (EACCES) **e PASSA
  com ele** (verificado nos dois sentidos).
- `real_client_present_shm_maps_layer_surface`
  (`polvo-compositor`): **FALHA sem o fix** (o erro idêntico
  do guest) **e PASSA com ele** (painel mapeado no servidor,
  1920x32, sem erro de protocolo).
- `wayland_client_preserves_pool_fd_across_close_before_flush`
  (`polvo-wayland`): fixa o comportamento observado do backend
  (o pool chega intacto mesmo com close + reuso antes do
  flush) — é o registro da hipótese falsificada.

## Efeito colateral encontrado (fora do escopo, registrado)

O `configure` inicial da layer-surface que o servidor envia é
**0x0** (`send_configure` na criação, antes do cliente pedir
tamanho/âncora) e nenhum `configure` novo chega após o commit
do cliente — o `layer_size()` do cliente fica `(0, 0)`. O shell
já contorna com o fallback (largura da saída + altura pedida),
então o painel fica 1280x32 no guest mesmo assim. Não corrigido
nesta fase: é outro comportamento do servidor, sem relação com
o `wl_shm`.

## Pendente

- **Ciclo 7 na VM:** o polvo-shell contra o compositor, com o
  fix — provar que o painel/dock apresentam (quadros + pixels
  no FrameStats) em vez de morrer no primeiro `present_shm`.
- **ISO nova** (build do commit b768427) e o polvo-shell sob o
  Niri — continuam pendentes; sem ela, a tarefa do Niri não
  anda.
- GPU Ironlake real, desempenho real, sessão longa real:
  pendentes para o hardware real do usuário (limite honesto
  de sempre).
