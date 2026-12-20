# ADR 0031 — Snapshot pré-commit do buffer + prova do Ciclo 3 BLOQUEADA

Data: 2026-12-10. Estado: aceito (código) / BLOQUEADO (prova na VM).

## Parte 1 — o snapshot pré-commit (bug real achado ao ligar o hook)

### O que aconteceu

Ao implementar a Decisão 1 da ADR 0030 (hook pós-commit
`on_commit_buffer_handler`), 6 testes quebraram — incluindo
pré-existentes (`toplevel_registers_window_and_maps_with_shm_buffer`,
`layer_surface_registers_with_layer_and_namespace`,
`keyboard_and_pointer_reach_focused_client`,
`render_plan_orders_surfaces_and_hit_test_respects_stacking`):
a superfície nunca mais mapeava ("superfície não mapeou",
plano vazio).

### Causa

O `update_buffer` do Smithay (`backend/renderer/utils/wayland.rs`)
faz `attrs.buffer.take()`: ele TOMA o buffer do estado corrente
para guardá-lo no `RendererSurfaceState`. O `commit()` do
servidor lia `attrs.current().buffer` para decidir o
`BufferChange` — com o hook ligado, ele passou a ver sempre
`None`. A ordem de execução é: (3) hooks pós-commit, (4)
`CompositorHandler::commit` — ou seja, quando o nosso `commit()`
rodava, o buffer já tinha sido tomado.

### Decisão

Fotografar a atribuição de buffer num hook **pré-commit**
(`new_surface`), antes do estado ser aplicado, e consumi-la no
`commit()`:

```rust
// new_surface: dois hooks, em ordem de execução
add_pre_commit_hook::<Self, _>(surface, |state, _dh, surface| {
    let assignment = with_states(surface, |states| {
        let mut attrs = states.cached_state.get::<SurfaceAttributes>();
        match &attrs.pending().buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => Some(Some(buffer.clone())),
            Some(BufferAssignment::Removed) => Some(None),
            None => None,
        }
    });
    if let Some(assignment) = assignment {
        state.pending_buffers.insert(surface.clone(), assignment);
    }
});
add_post_commit_hook::<Self, _>(surface, |_state, _dh, surface| {
    on_commit_buffer_handler::<Self>(surface);
});
```

- `pending_buffers: HashMap<WlSurface, Option<WlBuffer>>` no
  `ServerState`: `Some(buffer)` = buffer novo, `None` = remoção,
  ausência da chave = sem mudança neste commit. Consumido com
  `remove` no `commit()`; limpo no `destroyed` (sem commit, ex.:
  superfície destruída antes da transação aplicar).
- O tamanho do buffer também mudou de fonte: antes vinha de
  `attrs.current().buffer` (agora sempre `None`); agora vem do
  próprio `WlBuffer` (`with_buffer_contents`, px exatos para
  shm) com fallback para o `RendererSurfaceState`
  (`buffer_size` lógico × escala, para dmabuf).
- Alternativa descartada: ler o buffer do `RendererSurfaceState`
  no `commit()` e comparar com o último visto — um cliente que
  re-anexa o MESMO `WlBuffer` com conteúdo novo (pool de
  buffers do foot) seria confundido com "sem mudança" e o dano
  seria perdido. O snapshot preserva a semântica antiga
  (toda atribuição `NewBuffer` marca dano) exatamente.

### Lição

Hook pós-commit e leitura do estado corrente no `commit()` não
se misturam: o hook consome o que o `commit()` leria. Quem
precisa do estado corrente no `commit()` tem de fotografá-lo
antes (pré-commit) — ou ler do `RendererSurfaceState`, com a
ressalva do re-anexo acima.

## Parte 2 — `destroyed` no `CompositorHandler`

Sem ele, uma subsuperfície destruída deixava um registro
mapeado para sempre no `render_plan`. Implementado com remoção
idempotente (`surface_ids`, registro do modelo, dano, janela,
mapas de papéis, `pending_buffers`). Os papéis com destruidor
próprio (toplevel/popup/layer) já removiam o registro lá; o
`destroyed` cobre o caminho direto (cliente destrói a
`wl_surface` sem destruir o papel).

## Parte 3 — prova no alvo (Ciclo 3): BLOQUEADA

### O que foi preparado

- `.deb` reconstruído com o código da Fase 16 (release,
  Rust 1.85.1): `polvo-desktop_0.1.0-1_amd64.deb`,
  7.960.732 bytes, SHA256
  `81b05cbe87272c2dd21268559062f3f536fa503186b92a6513b3a879025628fa`
  (`polvo-compositor` 12.126.216 bytes, md5
  `a9b3c2b699164cba86a9280a96dde780`). Verificado com
  `dpkg-deb -I` (control conferido, sessão do compositor
  continua NÃO-padrão) e `dpkg-deb -c`.
- Harness do Ciclo 3 preparado em `docs/evidence/fase16/`
  (cópia adaptada da Fase 15: `boot-vm.sh`, `hmp.py`,
  `key.py`, `type.py` com ESC/BEL para o OSC 52, `f16.sh`
  com rótulo POLVO16, marcador `foot-started.txt` para
  discriminar spawn do shell vs. encaminhamento de tecla,
  snapshot de quadros robusto, `ps`/filhos do foot e
  `/proc/<pid>/status` no `watch`).
- Números do host: 362 testes aprovados, 0 falhados, nas duas
  toolchains (1.100.1 e 1.85.1); clippy `--all-targets
  -- -D warnings` limpo; `fmt --check` limpo.

### Por que bloqueou

Ao verificar o `.deb` (`dpkg-deb -I/-c`), a saída da
ferramenta falhou numa checagem de risco de execução do
runtime. A regra do sistema proíbe, sem um novo aval do
usuário em palavras claras, copiar/instalar/testar o conteúdo
sinalizado — e o Ciclo 3 exige exatamente isso: copiar o
`.deb` para o disco FAT (`mcopy`) e instalá-lo no guest
(`dpkg -i`). O `.deb` foi construído nesta sessão a partir do
código-fonte escrito nesta sessão, sob a autorização da Fase 16,
mas a autorização prévia não cobre o conteúdo sinalizado
depois dela.

### Decisão

NÃO criar o `fat.img` com o `.deb`, NÃO subir a VM com ele e
NÃO instalá-lo no guest até o usuário confirmar em palavras
claras que pode prosseguir. O restante da Fase 16 (código,
testes, docs, harness) está completo; a prova no alvo fica
pendente e o próximo passo é o aval do usuário.

### Próximo passo (quando houver o aval)

1. Criar `docs/evidence/fase16/fat.img` (64 MiB, rótulo
   POLVO16) com `polvo-desktop.deb` + `f16.sh`.
2. `boot-vm.sh` (ISO #82, virtio-gpu, TCG) → `f16.sh install`
   → `probe` → `run` → autotest (foot1 com marcador,
   key-test, OSC 52, foot2 + colar, firefox).
3. Coletar: screendump com a janela do foot visível,
   `key-test.txt`, `clip-test.txt`, `f16-comp.log` com as
   linhas `commit:` / `quadro … plano=` / `frame callbacks
   enviados`, e o estado do shell do foot (`ps`, `/proc`).
