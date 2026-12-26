# Tema visual do Polvo Desktop

Guia do tema (cores, medidas, componentes) e de como criar ou
alterar uma tela mantendo o estilo. As decisões que levaram a
ele estão em [ADR 0053](decisions/0053-tema-visual-mockup.md)
(painel, dock, janelas, overview) e
[ADR 0054](decisions/0054-etapa-visual-2-telas.md) (grade,
configurações rápidas, calendário, lançador, bloqueio,
Configurações).

## Princípios

- **Minimalista e GNOME-like**: painel preto fino, tudo o que
  flutua é pílula ou cartão arredondado, **um único destaque**,
  texto branco em Inter. Sem bordas, sem gradiente em
  componentes, sombra só em janela e popup.
- **Leve**: cores e medidas são constantes, ícones de traço vêm
  de cache (`icons.rs`), nada é rasterizado por quadro, sem
  alocação no caminho de renderização, sem blur.
- **Honesto**: se não há backend para um controle (ex.: escala
  da interface), não se desenha controle falso. Valor
  indisponível aparece como "indisponível", nunca inventado.

## Onde mora cada coisa

| O quê | Arquivo |
|---|---|
| Cores (paleta escura e clara) | `crates/polvo-shell/src/theme.rs` |
| Medidas, raios e tipografia | `crates/polvo-shell/src/metrics.rs` |
| Componentes reutilizáveis | `crates/polvo-shell/src/widgets.rs` |
| Ícones de traço | `crates/polvo-shell/src/icons.rs` |
| Fonte Inter embutida (400/500/600) | `crates/polvo-text/assets/` |
| Tema e destaque do usuário | `polvo-config` (`theme`, `accent`) |
| Telas | `panel.rs`, `dock.rs`, `overview.rs`, `grid.rs`, `quick_settings.rs`, `date_menu.rs`, `runner.rs`, `lock_ui.rs`, `settings_ui.rs` |

Regra de ouro: **nenhuma tela escreve cor ou número solto.**
Cor vem de `Theme`, medida vem de `metrics.rs`.

## Cores (tema escuro, padrão)

| Papel | Valor |
|---|---|
| Painel (sólido de propósito) | `#0a0a0e` |
| Popup (config. rápidas, calendário, lançador) | `#1b1b22` |
| Banner de notificação | `#24242c` |
| Janela / barra de título | `#1d1d23` / `#2a2a32` |
| Destaque (padrão azul) | `#7ea2ff` |
| Texto sobre o destaque | `#0a0a0e` |
| Perigo | `#f47067` |
| Pílula do painel | branco a 14% (aberta: 28%) |
| Desligado | branco a 10% |
| Foco de lista | destaque a 22% |
| Dock (vidro) | `rgba(16,16,24,0.74)` |
| Texto / secundário | branco / branco a 70% |
| Papel de parede | gradiente 160°: `#2a2352` → `#1e3a63` (55%) → `#17606a` |
| Overview e grade | gradiente 160°: `#1b1740` → `#152a49` → `#10454d` |
| Bloqueio / desbloquear | papel de parede escurecido a 0,38 / 0,62 |

> A tabela é um resumo: a fonte da verdade é `theme.rs`. Em
> caso de divergência, vale o código (e esta tabela deve ser
> corrigida).

**Tema claro** (derivado): mesmas formas, superfícies
`#fafafa` (barra `#ebebeb`, lateral `#f1f1f1`), texto escuro e
destaque `#3564d6`. O `#7ea2ff` não passa no contraste 4,5:1
sobre superfícies claras, por isso o claro usa outro azul.

**Destaque do usuário** (`accent` no config): `blue` (padrão),
`teal`, `purple`, `orange`, `pink`. Cada um tem variante para o
escuro e para o claro em `accent_color()`. Ligado/selecionado é
sempre fundo de destaque com texto `#0a0a0e`.

## Tipografia (Inter)

| Uso | Tamanho / peso |
|---|---|
| Painel e rótulos | 13 / 500 |
| Corpo | 14 / 400 |
| Secundário (mínimo do tema) | 12 / 400 |
| Título de seção | 16 / 600 |
| Título de página | 22 / 600 |
| Relógio de bloqueio | 150 / 600 (encolhe para nunca cortar) |
| Data do bloqueio | 26 / 500 |

Nada abaixo de 12 px. Se a Inter faltar, cai para a sans do
sistema.

## Medidas principais (px lógicos, referência 1280×720)

- Painel 32; pílula do painel 24, raio 12.
- Dock: raio 22, 14 acima da borda, ícone 44 raio 12.
- Janela: raio 12, barra 44 (Configurações: 46), só o botão
  fechar (circular 26).
- Popup: raio 20, padding 16, gap 14. Configurações rápidas 380;
  calendário/notificações 740; lançador 620 (raio 22).
- Tile 52 (raio 26); slider 36 (raio 18, sem bolinha);
  interruptor 44×24; botão circular 36; busca 420×40 (raio 20).
- Grade: 6 colunas, ícone 72 raio 18.
- Espaçamentos em múltiplos de 4. Alvos de clique ≥ 36
  (exceto as pílulas do painel, 24).

A lista completa e atual está em `metrics.rs`.

## Componentes prontos (`widgets.rs`)

`pill_button` (estilos `Panel`, `Secondary`, `Primary`),
`circular_button`, `qs_tile`, `slider`, `switch`, `segmented`,
`notification_card`, `notification_banner`, `search_field`,
`popup_shadow`, `centered_text`. Antes de desenhar algo novo,
veja se um deles já serve; se faltar um, crie ali, não na tela.

## Como fazer uma tela nova no estilo

1. **Escolha o fundo**: `draw_wallpaper` (desktop e popups) ou
   `draw_overview_background` (overview, grade, lançador).
2. **Posicione pelas medidas**: crie constantes novas em
   `metrics.rs` (com nome e comentário) para qualquer número
   novo; popups usam padding 16 e gap 14, e os do painel ficam
   a 40 px do topo.
3. **Pinte só com `Theme`**: se faltar uma cor, adicione um campo
   em `Theme`, preencha em `dark()` **e** em `light()`, e use
   o campo na tela.
4. **Monte com os widgets**; ligado = destaque, desligado =
   `off_bg`, foco de lista = `focus_bg`, ação destrutiva =
   `danger`.
5. **Ícones**: só os de traço de `icons.rs` (2 px, cantos
   arredondados). Ícone de app é quadrado arredondado colorido
   com glifo branco.
6. **Estados honestos**: carregando, vazio, indisponível e erro
   desenhados de verdade, sem dado inventado.
7. **Teclado**: tudo alcançável, foco visível (anel de 2 px no
   destaque), Esc fecha popups e diálogos.
8. **Teste**:
   - `cargo test -p polvo-shell` com um teste de cena (lista de
     retângulos/cores) para a tela, no padrão das existentes;
   - checar contraste dos textos com `contrast_ratio()` (mínimo
     4,5:1) nos dois temas;
   - captura pelo backend de software para comparar com o
     mockup (evidência fica em `docs/evidence/`, fora do git);
   - `cargo clippy --all-targets -- -D warnings` e
     `cargo fmt --check`.
9. **Registre**: ADR curta com o que mudou e o que **não** foi
   provado (GPU/hardware real); atualize `docs/STATUS.md`.

## Como mudar o tema

- **Cor do destaque ou claro/escuro (usuário)**: pelo app
  Configurações (Aparência) ou no TOML:
  ```toml
  theme = "dark"     # ou "light"
  accent = "blue"    # blue, teal, purple, orange, pink
  ```
- **Alterar a paleta do projeto**: edite `theme.rs` (`dark()` e
  `light()`), rode os testes de contraste e atualize esta página
  e a ADR correspondente.
- **Alterar uma medida**: edite só `metrics.rs`; confira as telas
  que a usam (busque o nome da constante).

## Armadilhas já resolvidas (não repetir)

- Painel translúcido deixava o título antigo aparecer atrás do
  novo: o painel é sólido.
- Sombra na dock gerava pontinhos ao lado do separador: sombra
  só em janela e popup.
- Cursor desenhado em (0,0) antes do primeiro movimento fazia um
  pixel claro no canto: só desenha depois de o ponteiro ser
  visto.
- Relógio de bloqueio cortado: mede o texto real e encolhe para
  caber em qualquer escala.
- Frestas de 1 px nos cantos da janela: placa de fundo na cor da
  barra atrás de barra e conteúdo.

## Fora do tema (por enquanto)

Animações novas, blur, tiling, seletor de escala (sem backend) e
a miniatura real de janela na overview (custo alto em hardware
antigo).
