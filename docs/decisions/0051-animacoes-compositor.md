# ADR 0051 — Animações simples e baratas do compositor

Data: 2026-12-20. Estado: aceita e implementada (prova por
testes automatizados com cliente Wayland in-process; VM e
hardware real pendentes — ver "Não provado").

## Contexto

A ADR 0050 adiou as animações porque abrir/fechar e trocar
de workspace animados exigiam interpolar no plano de
render e desenhar dois workspaces ao mesmo tempo. Esta
etapa faz exatamente isso, de forma contida: o modelo
(geometria, foco, workspace, minimizada) continua mudando
de imediato — a entrada nunca espera animação — e só o
desenho interpola por ~150–220 ms. A config `animations`
já existia (lida pelo shell/`polvo-settings`); o
compositor passa a honrá-la.

## Decisões

### 1. Interpolação no plano de render, módulo próprio

`animation.rs` concentra o estado e a matemática pura
(`ease_out_cubic`, quadro visual interpolado, camadas do
deslize, fantasmas) e o wiring do servidor (tick, captura
de fantasma, janela dona/renderizável, elementos do
fantasma). O `server.rs` ganhou só o campo, os tipos do
plano (`RenderItem` com alfa/escala/visual, `RenderPlan`
com fantasmas) e os gatilhos.

O plano de render calcula por superfície a posição
visual, o alfa e a escala do elemento:
`WaylandSurfaceRenderElement` com alfa +
`RescaleRenderElement` do Smithay quando a escala não é
1. Conteúdo, subsuperfícies, popups e a barra SSD seguem
o quadro visual da janela dona (mapeamento proporcional
do quadro do modelo para o visual; o toplevel mapeia pelo
retângulo de conteúdo, para o buffer atrasado do
maximizar esticar até o quadro visual em vez de ficar no
tamanho antigo dentro dele).

Dano: o tracker interno do `DrmCompositor` já danifica
elemento que se move ou muda de alfa (geometria antiga e
nova) — o dano real continua sendo a região afetada. O
nosso dano acumulado só decide se há quadro: o tick marca
a união visual∪quadro das janelas animando (saída inteira
no deslize) e, sem animação ativa, não marca nada.
Nenhum quadro é apresentado por causa das animações
quando nada anima; o timer de 16 ms já existia.

### 2. O que anima

- **Abrir** (180 ms): escala 0,92 → 1 sobre o centro +
  alfa 0 → 1, no primeiro buffer do toplevel. Remapa
  depois de desmapar não reanima.
- **Fechar** (160 ms): fantasma-silhueta (ver decisão 3).
- **Minimizar/restaurar** (180 ms): escala até 0,85,
  deslocamento para baixo e alfa; o modelo minimiza já
  (foco e estados imediatos) e o plano mantém a janela
  desenhável enquanto anima. Restaurar por Alt+Tab, dock,
  overview/IPC (foco que desminimiza) e ativação.
- **Maximizar/restaurar/snap** (180 ms): geometria do
  quadro visual corrente para o final, incluindo snap ao
  soltar o arrasto na borda. O `configure` do tamanho
  final sai já; o conteúdo escala no desenho até o buffer
  novo chegar. Tela cheia é imediata (a barra SSD some
  nela; animar mostraria a barra sumindo no meio).
- **Troca de workspace** (220 ms): deslize horizontal
  desenhando os dois workspaces (painel/dock layer-shell
  não deslizam). O modelo regista a troca (origem/destino
  com índices de antes da normalização dinâmica) e o
  servidor consome no tick — atalho, IPC do shell,
  ativação, mover seguindo e shell embutido animam pelo
  mesmo caminho. Foco de teclado e hit-test são do modelo
  e mudam já: janela saindo não recebe clique, janela
  entrando recebe mesmo com o visual ainda fora da tela.

Nova ação no meio redireciona sem salto: animação de
janela parte do visual corrente (maximizar → restaurar no
meio, minimizar → restaurar no meio); o deslize fotografa
os deslocamentos das camadas e recalcula os destinos
(voltar atrás continua de onde estava; ir a um terceiro
workspace desliza os três). Arrastar (grab Wayland/X11)
cancela a animação da janela — o desenho segue o
ponteiro.

### 3. Fechar: fantasma-silhueta, sem segurar buffer morto

Quando o cliente destrói a superfície, os estados dela
são limpos pelo Smithay: segurar a `wl_surface` morta
para desenhar o conteúdo não é seguro, e não existe
snapshot pronto neste compositor (capturar a textura
exigiria FBO/blit novo, sem prova possível sem GPU). A
versão segura: ao fechar uma janela visível, captura-se a
silhueta do quadro visual corrente — corpo na cor do
tema mais os retângulos da barra SSD — que encolhe
(1 → 0,94) e some em 160 ms, com buffers sólidos criados
uma vez e reusados. O conteúdo da janela não é
preservado e o título da barra não entra no fantasma:
limite honesto, não fingido. O fantasma desenha na
frente das janelas (abaixo do cursor), não na posição
exata de empilhamento da janela que fechou.

### 4. Desligável, sem custo desligado

`animations = false` na config: nenhum `start_*` cria
animação, o plano nem consulta transform (posição do
modelo, alfa 1, escala 1, sem fantasmas, sem janela de
outro workspace/minimizada) — comportamento imediato
idêntico ao anterior. Desligar no meio cancela tudo e
danifica a saída para o próximo quadro ser o estado
final.

### 5. Custo no hardware alvo (Ironlake, GLES 2.0)

Sem FBO/textura nova, sem trabalho de CPU por pixel, sem
alocação nova por quadro além dos `Vec` do plano/
elementos que já existiam (buffers da barra e do
fantasma reusados). Custo de GPU só durante a animação:
abrir/minimizar desenha a janela com alfa < 1 por
~180 ms (sem o corte de regiões opacas nessa área — o
elemento com alfa não declara região opaca); o deslize
desenha dois workspaces por ~220 ms, até ~2× os
fragmentos da saída, com alfa 1 e regiões opacas
ajudando a cortar o que está embaixo. Camada totalmente
fora da tela é cortada do plano (exceto o workspace
ativo entrando). Estimativa, não medição: sem GPU neste
host, o custo real só se prova no alvo.

### 6. Dependências: nenhuma nova

Só Smithay 0.7.0 pinado (`RescaleRenderElement`, alfa do
elemento de superfície) e crates internas. Pins
intocados.

## Não provado

- **VM/hardware real:** nenhuma animação foi vista na
  tela — sem QEMU/GPU neste host. A prova é o plano de
  render em teste automatizado (alfa/escala/posição no
  início/meio/fim, os dois workspaces no plano, fantasma
  após a janela sair do modelo, config desligada
  imediata) e a interpolação pura. Suavidade a 60 Hz,
  vsync, custo no Ironlake e o visual do fantasma só se
  provam no alvo.
- Popup X11 sem pai no modelo segue a janela X11 dona;
  popup de layer-shell não anima (não tem janela dona).
- Duas trocas de workspace antes do tick do shell
  embutido deslizam a partir do workspace intermédio (o
  registo do modelo guarda só a última troca); por atalho
  e IPC o tick é imediato e cada troca desliza.
