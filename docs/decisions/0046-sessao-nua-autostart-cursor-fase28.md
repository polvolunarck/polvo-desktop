# ADR 0046 — Sessão nua do compositor: autostart, primeiro quadro, cursor e saída pelo teclado

Data: 2026-12-14. Fase 28 (parte compositor).

## Contexto

No hardware real (Ironlake), a sessão do compositor próprio abriu com
**tela preta, nada mexia e nem o cursor do mouse aparecia**. Na VM ela
apresentava quadros — porque o harness sempre lançava um cliente
(`foot`) de fora. A sessão nua, como o LightDM a lança, nunca tinha
sido provada.

Diagnóstico (por construção, não por palpite):

1. O lançador só fazia `exec polvo-compositor --local-session`:
   nenhum cliente era lançado.
2. O shell embutido (mesmo processo, `LocalWindowManager`) não
   desenha nada — quem desenha painel/dock é o `polvo-shell`
   cliente layer-shell, que ninguém lançava.
3. `WAYLAND_DISPLAY` nunca era exportado: um filho da sessão não
   saberia onde conectar.
4. Sem dano de cliente, nenhum quadro era apresentado
   (`present_frames` só com dano) e o fundo era preto: modeset OK
   sem cliente era indistinguível de compositor morto.
5. Nenhum cursor era renderizado (nem software, nem
   `set_cursor`, nem plano de hardware).
6. Sem atalho de saída nem troca de VT: preso na tela preta.
7. `pick_connector_crtc` ignorava `connected` e o nome da saída —
   com vários `OutputCompositor`s, todos caíam no mesmo conector,
   mesmo desligado; conector/modo/CRTC escolhidos não eram logados.
8. Achado desta fase: os elementos iam ao `render_frame` do
   Smithay em ordem fundo→topo, mas o Smithay exige frente→fundo —
   o painel (Top) ficaria atrás de um toplevel em tela cheia.

## Decisão

1. **Exportar `WAYLAND_DISPLAY`** com o nome real do socket no
   processo da sessão (binário, caminho real) e no ambiente de
   cada filho do autostart.
2. **Primeiro quadro sem cliente**: dano total forçado na criação
   de cada `OutputCompositor` ativo + cor de fundo do tema
   (`#0a1929`, não preto) no `present_frame`. Modeset OK sem
   cliente mostra fundo + cursor.
3. **Autostart na sessão local** (`autostart.rs`): depois do
   socket existir e da checagem de saída ativa, lançar
   `polvo-shell` (ao lado do binário do compositor, senão `PATH`)
   e `foot` (`PATH`), com log de sucesso/falha por filho. Filho
   que morre é recolhido no tick e logado, **sem** relançar e
   **sem** derrubar o compositor; no fim da sessão os filhos são
   mortos. Desligável com `POLVO_COMPOSITOR_NO_AUTOSTART=1`
   (harness). O autostart NÃO roda no `LocalSession::new` —
   testes e host sem GPU não lançam clientes.
4. **Conector certo + log**: a sonda só lista conectores
   conectados no modelo (havendo algum); a escolha prefere
   conectado com o nome da saída, depois conectado, depois nome,
   depois qualquer elegível — com aviso explícito se nenhum
   conectado servir. Encoder sem CRTC ligado usa o primeiro CRTC
   possível. Todos os candidatos e a escolha (conector, estado,
   modo, CRTC) vão para o log, assim como a versão EGL e o suporte
   a dano (o Smithay não expõe a string do vendor GL neste ponto).
5. **Falhar alto sem saída**: no caminho real da sessão local, se
   `output_compositor_active_count() == 0` após a inicialização
   gráfica, a sessão encerra com erro e volta ao greeter, em vez
   de tela preta eterna. Escape consciente de dev/harness:
   `POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1`. Testes/probe não são
   afetados.
6. **Cursor software mínimo**: dois retângulos sólidos
   (`SolidColorRenderElement`, contorno escuro + miolo claro,
   12×18) na posição do ponteiro, na frente de tudo, com dano
   nas posições antiga/nova ao mover. Não é o cursor do cliente
   (`wl_pointer.set_cursor`) nem plano de hardware do DRM —
   é o mínimo honesto para o ponteiro ser visível; desenho de
   seta/tema e `set_cursor` ficam para fase futura.
7. **Ordem frente→fundo** ao montar os elementos do quadro
   (cursor, depois superfícies invertidas do plano fundo→topo).
8. **Sair pelo teclado**: Super+Q ou Ctrl+Alt+Backspace param o
   loop (volta ao greeter) e não são entregues ao cliente.
   **Troca de VT (Ctrl+Alt+F1..F12) continua pendente**: exige
   `switch_session` do libseat/logind e a sessão libseat hoje é
   movida para o libinput, sem ficar guardada para isso.

## Consequências

- A sessão nua (LightDM → `polvo-compositor-session`) passa a
  abrir com fundo do tema + cursor + painel/dock do
  `polvo-shell` + `foot`, ou a falhar alto voltando ao login.
- O harness da VM que lança os próprios clientes deve usar
  `POLVO_COMPOSITOR_NO_AUTOSTART=1` se não quiser o autostart;
  sem a variável, a prova da sessão nua é justamente não lançar
  nada de fora.
- Sem GPU, `--local-session` agora sai com erro (antes rodava
  sem saída); quem desenvolve usa o escape documentado.

## Não provado nesta fase

Quadro real no Ironlake, painel/dock/foot visíveis na sessão
nua, cursor seguindo o mouse real e o atalho de saída no
hardware — tudo depende da VM com a sessão nua (sem o harness
lançar cliente) e do reteste no hardware real.
