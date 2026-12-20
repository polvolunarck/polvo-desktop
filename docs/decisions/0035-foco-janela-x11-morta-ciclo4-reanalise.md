# ADR 0035 — Ciclo 4 re-analisado: o foco não caiu numa subsuperfície; ficou preso numa janela X11 morta

- **Status:** Aceito (Fase 18, 2026-12-10)
- **Contexto:** re-análise das evidências do Ciclo 4 (`docs/evidence/fase17/c4/`,
  `f17-comp.log`, screendumps `c4-08`–`c4-11`, `WAYLAND_DEBUG` do foot1/foot2)
  antes de implementar o fix de foco da Fase 18. A ADR 0034, item 4, dizia
  que "o foco caiu numa subsuperfície (`wl_surface@17`, filha do foot1,
  706×5)". **Essa leitura estava errada** — os dois "17" são de namespaces
  diferentes — e o fix da Fase 18 mira a causa real, não a imaginada.
  Esta ADR corrige o diagnóstico e registra as decisões.

## Decisões

### 1. O foco NÃO caiu numa subsuperfície — ficou preso na janela X11 morta

Evidência, em ordem:

- O id **de modelo** 17 é uma subsuperfície do foot (706×5, filha do
  toplevel id=11 — `subsuperfície registrada: id=17 pai=11`, 03:29:14).
- O id **de objeto Wayland** `wl_surface@17` é o que o log do Smithay
  (`send_keymap; focus=...`) mostra como foco do teclado de 03:36:32 em
  diante. São contadores independentes: o do modelo conta registros de
  superfície; o do protocolo conta objetos por cliente. A ADR 0034
  ligou os dois porque o número coincide.
- Às 03:36:32, `focus=wl_surface@17` com `ctrl=true` (o Ctrl+L): o
  popup do dropdown **ainda não existia** quando o Ctrl foi pressionado
  — logo `@17` era a superfície principal do Firefox (do XWayland:
  versão 4; as superfícies do foot são versão 5, `@3`). E o Ctrl+L
  **funcionou** (o dropdown abriu) — as teclas chegavam ao Firefox
  com o foco em `@17`. Se `@17` fosse a subsuperfície do foot, o
  Ctrl+L nunca teria chegado ao Firefox.
- Depois de 03:33:54 (`nenhum -> firefox-esr`), **nenhuma** linha
  `foco de teclado` aparece no log (só 4 no ciclo inteiro). O modelo
  nunca mudou o foco após o Firefox fechar.
- O plano caiu de 19 para 18 superfícies às 03:38:22 e o último quadro
  apresentado foi o 341, às 03:38:23. `c4-11.png` (03:40:22) já não
  mostra o Firefox. Mas `superfície destruída: id=21` (o Firefox)
  só aparece às 03:42:47, **no shutdown** — a `wl_surface` dele
  sobreviveu até o fim da sessão.
- Ou seja: a janela X11 sumiu da tela (o buffer morreu — `buffer_destroyed`
  desmapou a superfície), mas **nenhum `unmapped_window` nem
  `destroyed_window` do XWM chegou ao modelo** (ou chegou sem efeito):
  o modelo manteve o Firefox como janela focada, o `window_ids`
  continuou apontando para a superfície morta, e o
  `focused_window_surface` a devolveu — o seat manteve o foco nela
  (`foco=true` nas teclas de 03:41:10–18, que foram para o nada).
  O `sh /tmp/f17.sh stop` digitado nunca executou por isso, não por
  ter ido para uma subsuperfície.

**Correção (implementada nesta fase):**

- `focused_window_surface()` só devolve superfícies **toplevel ou popup
  VIVAS (mapeadas, com buffer)** — nunca subsuperfície, nunca
  layer-shell, nunca superfície desmapeada. Se a janela focada não tem
  superfície viva, cai para a próxima janela viva do mesmo workspace
  (menor id); sem janela viva, `None`.
- `refresh_keyboard_focus()` **repara o modelo** quando a janela focada
  é X11 e morreu sem aviso: o foco do modelo passa para a janela viva
  que recebeu o teclado (log `info`). O reparo é só para X11: um
  toplevel Wayland desmapeado pode ser transitório (o cliente remove o
  buffer e re-anexa), e a morte dele sempre chega pelo
  `toplevel_destroyed`/`destroyed`.
- O log de mudança de foco agora traz o **id de modelo + o papel**
  (`firefox-esr (id=21 Toplevel)`), não só o app_id — para a próxima
  vez não haver confusão de namespaces.
- `buffer_destroyed` loga (`info`) quando a superfície que perdeu o
  buffer era a do foco — é o evento que tirou o Firefox da tela no
  Ciclo 4 sem nenhum aviso do XWM.

Testes (host): `focus_falls_back_to_live_toplevel_when_focused_window_dies_silently`
(reproduz o Ciclo 4 no modelo: desmapa a superfície da janela focada
sem fechar a janela, com subsuperfície comitando ao lado; o foco cai
no toplevel restante e a tecla chega; inclui o "envenenamento" —
a subsuperfície inserida à força em `window_ids` — que o resolvedor
tem de ignorar). O teste pré-existente da Fase 17
(`x11_surface_in_window_ids_gets_keyboard_focus`) teve a pré-condição
atualizada: sem o registro X11, o foco agora cai para o foot (janela
viva) em vez de "nenhum" — é o comportamento novo, não uma regressão.

### 2. Tecla no Firefox — hipótese líder refinada: foco X no popup

O Smithay 0.7.0 **não gerencia o foco X**: não há nenhum `set_focus`
no `xwayland/xwm` (conferido na fonte) — o foco X fica com quem o
cliente X pedir. O Firefox/GTK move o foco X para o popup
override-redirect quando o dropdown abre. A favor de (a):

- Ctrl+L funcionou com o popup fechado; `polvo` não entrou na barra
  com o popup aberto; a linha de sugestão azul ficou vazia
  (`c4-09-crop.png`, 03:36:53).
- A janela principal **apresentou buffers novos** depois da digitação
  (`commit id=21 ... buffer=novo` até 03:38:21) — contra a hipótese
  (b) de "buffer não apresentado", pelo menos para a janela principal.
- A barra **redesenhou depois** (`c4-10.png`, 03:38:13, com URL) — a
  apresentação funciona.

O popup em si: 196 linhas `commit ignorado: superfície sem registro
no modelo`, **só enquanto o Firefox vivia** (03:34–03:38) — uma
superfície comitando sem registro. Ele aparece no screendump
(`c4-09.png`) porque o XWayland o compõe dentro do buffer da janela
principal (janela filha do X) — não porque o nosso `render_plan` o
desenhasse (o plano ficou em 19, sem ele). Sem o log de associação,
não dá para afirmar qual janela X11 é dona desses commits.

**Correção (implementada nesta fase):**

- Popup override-redirect entra no modelo como `SurfaceRole::Popup`
  (`register_x11_popup_surface`): vai para o `render_plan` e recebe
  commits, mas **nunca** entra em `window_ids` — não vira foco de
  teclado nem rouba o foco ao abrir. `mapped_override_redirect_window`
  passa a registrar a superfície já existente (antes, nunca olhava —
  a assimetria com o `map_window_request`, que olha); a
  `surface_associated` registra o popup mesmo antes do mapa.
- `map_window_request`, `unmapped_window`, `destroyed_window` e
  `surface_associated` agora logam (`info`) com id da janela X11,
  classe e título — no Ciclo 4, nenhum desses eventos apareceu no log
  e foi impossível dizer se o XWM avisou ou não.
- `POLVO_XWAYLAND_LOG=/caminho/arquivo`: o stderr `-verbose` do
  XWayland (antes descartado com `Stdio::null()`) vai para o arquivo
  — é onde as mudanças de foco X aparecem. O Ciclo 5 usa isto.

**O que decide no Ciclo 5:** digitar num campo de texto de uma
página local (sem popup — `file:///tmp/f18-test.html` com um
`<input>`). Se o texto aparece, as teclas chegam ao Firefox e o
popup era o culpado; se não aparece, o problema é maior (foco X ou
keymap) e fica para a próxima fase com o log do XWayland.

### 3. O que NÃO muda

- A sessão padrão continua Polvo Desktop sobre Niri; a sessão do
  compositor próprio é só mais uma opção de login.
- O KDL corrigido (`//`, sem `#`) já está no `.deb` da Fase 18 —
  só chega ao sistema na próxima build da ISO (v0.2-candidate).

## Consequências

- 369 testes aprovados, 0 falhados (366 + 3 novos: 2 de foco/popup,
  1 do `POLVO_XWAYLAND_LOG`), nas duas toolchains (1.100.1 e 1.85.1),
  clippy e fmt limpos.
- `.deb` Fase 18: 7.969.430 bytes, SHA256
  `0f52eb8579532d6a18aa2bad580d2a0aafde93d488c1213d571dcf0400396f8d`
  (`polvo-compositor` 12.155.264 bytes).
- Ciclo 5 (a executar): re-provar foco após fechar janela X11
  (digitar no foot restante), tecla no Firefox com texto visível
  (campo de página local + barra de endereço), ponteiro no guest
  (`libinput debug-events` antes do ciclo), login gráfico com digitação.
