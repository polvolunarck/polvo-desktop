# ADR 0053 — Tema visual do mockup (painel, dock, janelas, overview, bloqueio)

Data: 2026-12-20. Referências do usuário:
`1000188144_1_webv.png` (overview) e `1000188145_2_cy9h.png`
(desktop), medidas em px lógicos a 1280×720.

## Decisão

Aplicar o visual do mockup em todas as superfícies, com as
medidas centralizadas (`crates/polvo-shell/src/metrics.rs` no
shell; constantes nomeadas no compositor):

- **Paleta**: painel sólido `#0a0a0e`; dock
  `rgba(16,16,24,0.74)` raio 22; seleção/accent padrão
  `#7ea2ff` (config `accent = "blue"` passa a ser o padrão);
  janela escura `#1d1d23`/barra `#2a2a32`, clara
  `#fafafa`/`#ebebeb` (config `theme`); papel de parede
  gradiente 160° `#2a2352 → #1e3a63 (55%) → #17606a` com
  círculos suaves translúcidos da referência. Overview usa o
  gradiente escuro `#1b1740 → #152a49 → #10454d`.
- **Painel 32**: pílula Atividades + indicador de workspaces
  (pílula branca ativa), data/hora centrada
  (`dom 20 dez  08:52`), pílula única de indicadores com
  ícones de traço. Sem título da janela focada.
- **Dock flutuante** centrado, 14 px acima da borda, tiles
  coloridos 44×44 raio 12 (pasta azul, globo laranja,
  terminal escuro, configurações roxo, grade 3×3 à direita
  após separador), ponto branco sob app aberto. Layer `Top`
  (sempre acima das janelas) com região de entrada só na
  pílula — a faixa transparente não rouba clique.
- **Janelas SSD**: inicial ~60%×60% centrada, raio 12,
  sombra focada `0 10px 34px rgba(0,0,0,0.5)` / outras
  `0 6px 22px rgba(0,0,0,0.35)`, barra 44 com título
  centrado 14/600 e **só o botão fechar** circular 26 à
  direita. Minimizar/maximizar seguem por atalho, duplo
  clique e pedidos do cliente. Maximizada/tela cheia sem
  raio nem sombra; snap mantém raio/sombra (recorte por
  lado encostado não vale o custo agora).
- **Overview** tela cheia centrada: busca 420×40, miniaturas
  de workspace 200×112 com anel accent, cartões de janela
  ~440×270 com anel no selecionado e nome do app abaixo,
  faixa do painel no topo e dock visível embaixo (réplica
  desenhada na cena da overview; o clique continua da
  overview — diferença registrada).
- **Bloqueio**: fundo preto sólido (pedido do usuário em
  2026-12-20, depois da primeira versão sobre o gradiente),
  relógio gigante mantido, medindo os pares reais
  e encolhendo para caber em 92% da largura em qualquer
  escala.
- **Tipografia Inter**: subconjunto latino (U+0020–007E,
  U+00A0–00FF e pontuação) dos pesos 400/500/600 embutido
  em base64 (`crates/polvo-text/assets/`, ~137 KB de TTF,
  ~189 KB em b64+licença), licença OFL 1.1 junto
  (`LICENSE-Inter.txt`, sem nome reservado declarado, a
  família continua "Inter"; script de geração em
  `assets/fonts/make-inter-subset.py`). `Bold` mapeia para
  600. Sem Inter, cai para a sans do sistema.
- **Renderer**: gradiente de três paradas e pesos de fonte
  nos dois backends (software e GLES, vértice +8 floats);
  cantos/sombra já existiam nos dois. No compositor, dois
  programas GLSL compilados uma vez e cacheados
  (`visual.rs`): pixel (papel de parede, sombra SDF, barra
  arredondada com círculo fechar) e textura (recorte dos
  cantos inferiores do conteúdo SSD). Se a GPU recusar o
  shader, cai para retângulos sólidos e cor de fundo — sem
  retentar por quadro.
- `dock_size` saiu da config: a geometria do dock é a do
  tema; campo antigo no TOML é ignorado, não erro.

## Limites honestos

- **Sem miniatura real de janela na overview**: exigiria
  capturar buffers no compositor e passar pelo IPC (que não
  carrega geometria nem pixels) — custo/risco altos no
  Ironlake/llvmpipe. O cartão tem o mesmo layout do mockup
  com ícone/título/nome reais; a miniatura de workspace
  mostra gradiente + retângulos em cascata (posição
  ilustrativa). Não fingimos conteúdo.
- CSD e X11 não ganham raio/sombra nossos (CSD já tem os
  próprios; X11 fica como estava).
- O shader do compositor e o novo visual **não foram
  provados em GPU/hardware real nem em VM** nesta etapa:
  prova é teste in-process + captura pelo backend de
  software (`docs/evidence/visual/`, fora do git).

## Defeitos da prova VM corrigidos aqui

Dock atrás de janela (layer `Top` + região de entrada);
overview no canto (reescrita centrada); título fantasma
(painel sólido + `Clear`, sem título); janela CSD GTK
crescendo (geometria `set_window_geometry` honrada no
modelo, na posição da superfície e no hit-test — clique na
margem de sombra não é do cliente); `active_window_id`
velho ao mover seguindo (origem atualizada); relógio de
bloqueio cortado (pares reais medidos).
