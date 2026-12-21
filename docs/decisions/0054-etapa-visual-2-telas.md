# ADR 0054 — Etapa visual 2 (grade, QS, calendário, lançador, bloqueio, Configurações)

Data: 2026-12-20. Referência do usuário: zip de mockups
HTML (`Polvo_Desktop_pr_via-project_4_t3xg.zip`, artboards
1280×720: Grade, Configurações rápidas, Calendário e
notificações, Lançador e busca, Bloqueio, Desbloquear, App
Configurações, Guia de estilo), lido como texto, nada
executado de dentro.

## Decisão

Completar as telas restantes no estilo do ADR 0053, com
cores em `theme.rs`, medidas em `metrics.rs` e componentes
reutilizáveis novos em `widgets.rs` (botão pílula/circular,
tile de QS, slider sem bolinha, interruptor, segmentado,
cartão/banner de notificação, campo de busca). Tema claro
e accent do `polvo-config` valem em todas as telas
(padrão `#7ea2ff`; claro `#3564d6`).

- **Grade** (`grid.rs`): fundo de overview, busca 420×40,
  6 colunas, ícones 72 raio 18 com tile colorido/glifo do
  mockup (ícone real do catálogo quando o app é
  desconhecido), páginas pílula 22×8 + bolinhas, dock
  visível com "Mostrar aplicativos" realçado a 0,30.
- **Configurações rápidas** (popup 380, raio 20): pílula de
  bateria + 4 circulares (captura, configurações, bloquear,
  desligar), sliders de volume/brilho com valor real ou
  "indisponível" honesto, 6 tiles em 2 colunas (Wi-Fi,
  Bluetooth, Energia, Não perturbe, Tema escuro, Modo
  avião) com estado real. Não perturbe e Modo avião são
  flags novas persistidas no config; Modo avião desliga/
  religa Wi-Fi+Bluetooth de verdade. Desligar pede dois
  cliques e chama o logind; captura usa `grim` se existir
  e avisa se não existir. Pílula de status do painel a
  0,28 com o popup aberto.
- **Calendário/notificações** (`date_menu.rs`, popup 740):
  esquerda com cartões reais da central, "Limpar", ações e
  interruptor Não perturbe; direita com calendário real do
  mês, hoje em círculo de destaque com texto escuro, outros
  meses a 0,55. Banner de notificação nova no topo (raio
  20, ~5 s), suprimido por Não perturbe sem perder a
  notificação da central.
- **Lançador/busca** (`runner.rs`, cartão 620): campo 52
  com chip Esc, seções "Aplicativos" (busca real do
  catálogo) e "Arquivos recentes" (reais, de
  `recently-used.xbel`), linhas 56, foco
  `rgba(126,162,255,0.22)`, rodapé de dicas. Abre pelo
  clique na busca da overview; digitar na overview continua
  filtrando janelas.
- **Bloqueio/desbloquear** (`lock_ui.rs`, cena pura
  compartilhada entre compositor e captura): **troca
  registrada** — o fundo preto sólido do ADR 0052 sai; entra
  o papel de parede escurecido a 0,38 (0,62 no desbloquear)
  e os dois-pontos de duas cores (cima `#f47067`, baixo
  branco 0,55), por instrução mais recente do usuário.
  Relógio `HH:MM:SS` 150/600 que encolhe para nunca
  cortar, data por extenso, dica exata "Pressione Enter ou
  arraste para cima para desbloquear", pílula rede/bateria
  lida do sysfs. Desbloquear: avatar 96, senha 320×48 com
  mostrar senha, Cancelar/Desbloquear, "Trocar de usuário"
  avisa indisponível nesta sessão em vez de fingir. PAM
  continua real; parado no relógio repinta só a faixa do
  relógio, no máximo 1×/s. O fundo atrás de cliente
  `ext-session-lock-v1` continua preto sólido.
- **Configurações** (`settings_ui.rs` + GUI em
  `apps/polvo-settings`): janela clara 1000×560, lateral
  240 `#f1f1f1`, ativo `rgba(53,100,214,0.16)`, cartões
  Claro/Escuro com borda 3px no escolhido, destaques em
  círculos 36 com anel, lista branca de linhas 56. A GUI é
  cliente xdg-toplevel real (`polvo-wayland` ganhou
  `create_toplevel`); Aparência grava tema/accent/
  animações/segundos no config; as outras páginas mostram
  estado real dos serviços ou "Indisponível". Sem
  segmentado de escala: não há backend de escala para
  aplicar, então não desenhamos controle falso (diferença
  para o mockup). CLI preservada sem Wayland.

## Defeitos tratados

- Pixel claro no canto superior esquerdo: era o cursor
  software desenhado em (0,0) antes de qualquer movimento.
  Não desenha sem `pointer_seen`.
- Pontinhos cinzas no separador do dock: sombra do dock
  removida (sombra só em janela/popup), separador 28px
  centrado na cor do tema.
- Linha azul-clara nos cantos da janela: placa de fundo na
  cor da barra atrás de barra+conteúdo (modo shader
  `BACKING`), fechando a fresta de 1px/AA. Causa em GPU não
  provada; maximizada/tela cheia sem raio/sombra/placa,
  snap mantém os três.
- Padding do terminal é do cliente foot: `foot.ini` nosso
  (`pad=16x16`, cores da janela escura) instalado em
  `/usr/share/polvo-desktop/` e passado com `--config`
  pelo autostart. Terminal aberto por outro caminho pode
  não usar essa config.

## Diferenças honestas para o mockup

Hora da notificação a 12px (mínimo da especificação), não
11px; perigo no tema claro `#c23a33` por contraste ≥4,5:1;
sem segmentado de escala nas Configurações; desligar com
dois cliques; captura depende do `grim`; "Trocar de
usuário" indisponível sem greeter; entrada do lançador pelo
clique na busca da overview.

## Não provado

Capturas por software (`docs/evidence/visual2/`, fora do
git) provam o desenho das cenas, não GPU/Ironlake/hardware
real, PAM real na tela nova, D-Bus/Wi-Fi/Bluetooth reais,
`grim`, desligar pelo logind, xdg em compositor real nem
foot com a config instalada. Sem ISO/release nesta etapa.
