# ADR 0049 — Protocolos do compositor: decoração SSD, escala fracionária, viewporter e extras

Data: 2026-12-20. Estado: aceita e implementada (prova por
testes automatizados com cliente Wayland in-process; VM e
hardware real pendentes — ver "Não provado").

## Contexto

Depois do layout flutuante (ADR 0048), o compositor só
anunciava xdg-shell, layer-shell, seat, shm, output,
data-device e xwayland-shell. Janela sem decoração do
cliente não tinha barra nem botões; cliente com escala
fracionária não tinha como saber a escala nem submeter
buffer escalado com destino lógico; ativar uma janela de
outro processo, seleção primária e forma de cursor não
existiam. Tudo isto já existe no Smithay 0.7.0 pinado —
nenhuma dependência externa nova foi necessária (só a
feature `unstable` do `wayland-protocols` ficou explícita
no workspace, para o cliente de teste falar os protocolos
unstable; o Smithay já a habilitava por unificação, e a
dependência interna `polvo-text` para o título da barra).

Código novo fora do `server.rs`: `decoration.rs` (barra
SSD: geometria, hit-test, render, botões/arrasto) e
`protocols.rs` (estados dos globais e handlers). O
`server.rs` ganhou só wiring (campo único
`ProtocolsState`, `delegate_*!`, pontos de foco/clique/
sync e a intercalação da decoração no quadro).

## Decisões

### 1. xdg-decoration: SSD padrão, CSD respeitado

Cliente que cria o objeto de decoração e não pede modo
(ou pede `server_side`, ou faz `unset_mode`) recebe
decoração do servidor; quem pede `client_side` desenha a
própria e não ganha barra nossa. Cliente que nunca cria
o objeto não negociou nada — pelo protocolo continua a
se decorar como quiser — e NÃO desenhamos barra por cima
(seria decoração dupla). Janelas X11 também não ganham
barra nesta etapa (a decoração delas é do cliente X11).

A barra tem 32 px: título à esquerda (rasterizado com o
`polvo-text`, cache por título/foco/largura; sem fonte no
sistema, barra sem texto), botões minimizar/maximizar/
fechar à direita na ordem GNOME, cor por foco. Botões
funcionam (fechar pede o fecho ao cliente, maximizar
alterna, minimizar esconde), arrastar pela barra move
com snap ao soltar, duplo clique na barra maximiza/
restaura e as bordas do quadro redimensionam — tudo
reaproveitando o grab e as operações da ADR 0048
(`begin_move_resize_grab` extraído do pedido do cliente).
Clique na decoração nunca é entregue ao cliente, e o
ponteiro sobre a barra não foca a superfície.

Geometria: a do modelo é o quadro externo. Com SSD fora
de tela cheia, o `configure` pede o tamanho do conteúdo
(quadro − barra), a superfície fica deslocada da barra e
o buffer do cliente volta a somar a barra no modelo;
trocar SSD↔CSD mantém o quadro e só muda o tamanho
pedido. Em tela cheia a barra some. As capacidades
`wm_capabilities` (maximizar/tela cheia/minimizar) são
anunciadas no configure, para os botões da decoração do
cliente existirem.

Render pelo caminho existente: retângulos sólidos
(`SolidColorRenderElement`, como o cursor) intercalados
na ordem de empilhamento logo acima da superfície da
janela, mais o título como `MemoryRenderBuffer`. Buffers
criados uma vez por janela e reusados; retângulos em
array fixo; título só re-rasteriza quando título, foco
ou largura mudam — a decoração não aloca por quadro (os
`Vec` do plano/elementos já existiam).

### 2. fractional-scale + viewporter

A escala preferida anunciada (`wp_fractional_scale_v1`)
é a da saída primária do modelo (`scale_120`, a mesma do
`wl_output`), ao criar o objeto e quando a escala muda
(`sync_outputs` agora também atualiza escala de saídas
já anunciadas e reanuncia às superfícies). O tamanho
lógico de uma superfície no modelo passa a ser o destino
do viewport quando o cliente usa `wp_viewporter`, ou o
buffer dividido pelo `buffer_scale` — hit-test, geometria
e dano usam o tamanho lógico; o render do Smithay já
honrava o viewport no elemento. Cliente sem os dois
protocolos continua como antes. Não há ainda caminho de
configuração para mudar a escala da saída em produção
(o modelo suporta; quem define é a sonda/teste), nem
`wl_surface.enter` por saída — a escala chega pelo
evento fractional e pelo `wl_output`.

### 3. xdg-activation, primary-selection, cursor-shape

- **xdg-activation:** token de uso único, válido por
  10 s, tokens velhos podados ao criar outro. Ativar
  troca para o workspace da janela, restaura se
  minimizada e foca (modelo e seat). Token fabricado,
  reusado ou velho é ignorado.
- **primary-selection:** anunciada entre clientes
  Wayland, oferta seguindo o foco do teclado como o
  clipboard, registro separado (não apaga o clipboard).
  Relação com a Fase 21 (ADR 0040): lá decidiu-se NÃO
  pontear o Primary para o X11, e isso continua —
  `allow_selection_access` segue só Clipboard e a
  seleção primária do X11 segue ignorada. O que muda é
  só entre clientes Wayland.
- **cursor-shape:** a forma pedida muda a geometria do
  cursor software existente por categoria (texto =
  barrinha, redimensionar = barra no eixo, etc.) e
  `hidden` (via `wl_pointer.set_cursor` sem superfície)
  esconde. Sem tema de cursor e sem render do cursor de
  superfície do cliente — esse continua caindo no cursor
  software como reserva, como antes. Tablet não é
  anunciado, então o caminho de tablet do protocolo
  nunca dispara.

Fora de escopo mantido: session-lock, dmabuf, menu de
janela no clique direito da barra, decoração KDE,
tiling, layout multi-monitor.

## Não provado

- **VM/hardware real:** barra desenhada na tela, botões
  com mouse real, clientes reais (foot/GTK/Chromium)
  negociando SSD/CSD, escala fracionária num monitor de
  verdade e cursor-shape visual não foram provados nesta
  etapa — sem QEMU/GPU neste host, a prova é o cliente
  Wayland in-process (negociação SSD/CSD/unset, botões,
  arrasto/snap/duplo clique/borda, título em cache,
  escala anunciada e atualizada, destino do viewport e
  `buffer_scale`, ativação de uso único, seleção primária
  lida por outro cliente, forma de cursor), nas duas
  toolchains.
- Cliente que ignora o `configure` de conteúdo com SSD
  desenha no tamanho dele abaixo da barra; a geometria
  do modelo acompanha o buffer (quadro cresce), como já
  acontecia sem decoração.
