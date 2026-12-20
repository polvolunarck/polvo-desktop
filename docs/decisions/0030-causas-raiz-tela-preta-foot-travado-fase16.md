# ADR 0030 — Ciclo 3 / Fase 16: causas raiz da tela preta e do foot travado

Data: 2026-12-10. Estado: aceito (código implementado e provado no host;
prova na VM BLOQUEADA — ver ADR 0031).

## Contexto

O Ciclo 2 da Fase 15 provou o quadro apresentado (presented=2,
vblanks=2, failed=0) mas deixou três sintomas sem causa provada
(`docs/evidence/fase15/c2/DIAGNOSIS.md`, Achados 3–4):

1. Tela preta: o quadro 1 foi apresentado sem conteúdo do foot.
2. Só 2 quadros: só o primeiro buffer de cada superfície nova
   produzia um quadro; os commits seguintes do foot não geravam
   dano nem quadro.
3. Teclas chegavam ao foot (147 eventos `wl_keyboard.key` com
   códigos certos, WAYLAND_DEBUG) mas nada era executado.

As hipóteses do Ciclo 2 eram: (a) o `commit` não marca dano após
o primeiro mapa; (b) a superfície não entra no `render_plan`;
(c) o `render_elements` devolve `Ok(None)` para o SHM do foot
sem logar. A Fase 16 instrumentou o `commit`/`render_plan` e
leu o Smithay 0.7.0 (fonte local em `~/.cargo/registry`) para
decidir com evidência, não por palpite.

## Decisão 1 — registrar o `on_commit_buffer_handler` (causa raiz da tela preta)

### Evidência

- `smithay-0.7.0/src/backend/renderer/utils/wayland.rs`,
  `import_surface`: "This will do nothing, if you are not using
  `on_commit_buffer_handler` to let smithay handle buffer
  management." Sem o `RendererSurfaceStateUserData` na superfície,
  o `import_surface` retorna `Ok(())` sem importar nada.
- `WaylandSurfaceRenderElement::from_surface` devolve `Ok(None)`
  sem `RendererSurfaceStateUserData` — em silêncio.
- O servidor da Fase 15 nunca registrava o hook: nenhuma
  ocorrência de `on_commit_buffer_handler` /
  `add_pre_commit_hook` / `add_post_commit_hook` em
  `crates/polvo-compositor/src/`.
- O log do Ciclo 2 confirma: zero "elemento da superfície
  falhou" (nenhum `Err`), presented=2, tela preta. O
  `DrmCompositor` apresentou só a cor de fundo sobre o dano
  (o tracker vê dano total no primeiro quadro mesmo sem
  elementos).

### Decisão

Registrar o hook como **pós-commit** em
`CompositorHandler::new_surface` (`server.rs`):

```rust
add_post_commit_hook::<Self, _>(surface, |_state, _dh, surface| {
    on_commit_buffer_handler::<Self>(surface);
});
```

Pós-commit (não pré-commit) porque o `update_buffer` lê o
estado `current()` — só válido depois do commit do estado
(ordem documentada em `wayland::compositor`, Smithay 0.7.0:
1. pré-commit, 2. aplica o estado, 3. pós-commit,
4. `CompositorHandler::commit`). O padrão é o mesmo dos
handlers do xdg-shell/layer-shell do Smithay, que registram
seus hooks pós-commit na criação da superfície.

### Consequência descoberta na hora (ver ADR 0031)

O `update_buffer` TOMA o buffer do estado corrente
(`attrs.buffer.take()`). O `commit()` do servidor lia
`attrs.current().buffer` para decidir o `BufferChange` — com
o hook ligado, ele passou a ver sempre `None` e 6 testes
quebraram (a superfície nunca mais mapeava). A correção foi o
snapshot pré-commit (ADR 0031), não remover o hook.

## Decisão 2 — enviar `wl_callback.done` por quadro (causa raiz do foot travado)

### Evidência

- `f15-foot1.log` (Ciclo 2): `wl_surface#3.frame(wl_callback#47)`
  pedido; `.done` nunca enviado; UM SÓ `attach` à superfície
  principal em todo o log; nenhum `attach`/`commit` depois das
  teclas (o foot nunca redesenhou após a entrada).
- O `SurfaceAttributes.frame_callbacks` do Smithay só é drenado
  por quem chama `callback.done(...)` — o servidor nunca o fazia.
- O foot trava o loop de render no frame callback: sem o `done`,
  nunca commita o segundo buffer — o que explica o sintoma 2
  (só o primeiro buffer produz quadro) e o sintoma 3 (a entrada
  fica represada junto, sem redesenho após as teclas).

### Decisão

Em `present_frames`, depois que o quadro da saída foi
enfileirado (`Ok(true)`) — ou consumido sem mudança visual
(`Ok(false)`, ver abaixo) — enviar o `done` às superfícies do
plano da saída, com as suas subsurfaces (árvore, via
`with_surface_tree_downward`; os callbacks são drenados com
`take`, então uma subsuperfície que aparece no plano e na
árvore do pai recebe um só `done`). O tempo é o `time_ms()` do
servidor. É o padrão do anvil/Smithay: o `done` é o sinal de
ritmo do cliente após o enfileiramento (o quadro já está no
page-flip); o vblank continua sendo registrado em `on_vblank`.

O `Ok(false)` também envia: sem mudança visual o tracker não
viu dano, mas o cliente já commitou e pediu o callback — sem o
`done` ele travaria para sempre (nada mais geraria dano). O
callback é um sinal de ritmo; um quadro sem mudança visual
ainda é um quadro processado.

## Decisão 3 — registrar subsurfaces no modelo (`new_subsurface`)

### Evidência

- Não há `SubcompositorHandler` separado no Smithay 0.7.0: o
  `new_subsurface` é um método do `CompositorHandler` (o
  `delegate_compositor!` já delega `wl_subcompositor` /
  `wl_subsurface`, e o `CompositorState` chama
  `state.new_subsurface(&surface, &parent)`).
- O `f15-foot1.log` mostra o foot criando 8 subsurfaces
  (barras de rolagem, cursor) — nenhuma entrava em
  `surface_ids`; os commits delas caíam no `return` inicial
  do `commit()`.
- `SurfaceView::from_states` (Smithay) soma o deslocamento da
  subsuperfície (`SubsurfaceCachedState.location`) à posição —
  mas só no helper de árvore; o nosso `render_elements`
  (por superfície) usa a posição do plano direto, sem somar.

### Decisão

Override de `new_subsurface` em `ServerState`: registra a
subsuperfície no modelo (`SurfaceRole::Subsurface`, com o
`app_id` do pai). No `commit`, a posição é pai + deslocamento
do `SubsurfaceCachedState` (`update_subsurface_position`,
também no commit sem buffer novo — um `set_position` move sem
novo buffer). No `render_plan`, a subsuperfície usa a posição
do registro (pai + deslocamento, já somados — sem dupla
contagem, pois o `from_surface` não soma o `view.offset`).

## Decisão 4 — instrumentação permanente (não só debug de ciclo)

- `commit()`: um `log::debug!` por commit (id, papel, app_id,
  mudança de buffer, tamanho, mapeou).
- `render_elements_for_plan`: o `Ok(None)` (antes silencioso)
  agora loga a identidade da superfície — o silêncio do
  `None` foi o que escondeu a causa raiz no Ciclo 2.
- `present_frames`: log por quadro (plano, elementos,
  dano) + `frame callbacks enviados: N`.
- `commit()` sem registro e `new_subsurface` sem pai: log de
  debug em vez de `return` silencioso.

## Testes novos (host, sem GPU)

- `commit_buffer_handler_imports_shm_buffer`: o buffer shm
  commitado aparece no `RendererSurfaceState` (prova o hook).
- `frame_callback_reaches_client_after_present`: o `done`
  chega ao cliente e é drenado (sem duplicata no segundo envio).
- `subsurface_registers_maps_and_enters_render_plan`: a
  subsuperfície mapeia, fica em pai + (10, 20) e entra no plano
  acima do pai.

Total: 362 testes aprovados, 0 falhados (359 da Fase 15 + 3),
nas duas toolchains (1.100.1 e 1.85.1), clippy e fmt limpos.

## O que NÃO está provado aqui

- Janela do foot visível, tecla executada e clipboard na VM:
  a prova no alvo está BLOQUEADA (ADR 0031) — o código só foi
  provado no host (mecanismos) e ainda não no alvo (quadros
  reais). O `present_frames` sem GPU continua 0, como antes.
- O shell do foot no guest (`ps`, `/proc/<pid>/status`) e o
  cliente mínimo de entrada: pendentes para o ciclo de VM.
