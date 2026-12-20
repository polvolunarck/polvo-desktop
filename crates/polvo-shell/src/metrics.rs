//! Medidas do tema visual (mockup do usuário, px lógicos a
//! 1280×720). Todas as superfícies do shell leem daqui — nenhum
//! número mágico espalhado por painel/dock/overview. Em outras
//! resoluções as medidas são as mesmas px lógicos (a escala da
//! saída cuida do resto); só o que é proporcional (miniaturas da
//! overview) escala com a largura, com teto nestas constantes.

/// Altura do painel superior.
pub const PANEL_HEIGHT: u32 = 32;
/// Pílulas do painel (Atividades / indicadores).
pub const PANEL_PILL_HEIGHT: u32 = 24;
pub const PANEL_PILL_RADIUS: u32 = 12;
/// Respiro lateral do painel.
pub const PANEL_PADDING_X: i32 = 8;
/// Texto do painel.
pub const PANEL_FONT_SIZE: f32 = 13.0;
/// Porcentagem da bateria na pílula de indicadores.
pub const PANEL_BATTERY_FONT_SIZE: f32 = 12.0;
/// Ícones de traço da pílula de indicadores.
pub const PANEL_ICON_SIZE: u32 = 16;
/// Espaço entre itens da pílula de indicadores.
pub const PANEL_INDICATOR_GAP: i32 = 12;
/// Indicador de workspaces: pílula do ativo e círculos.
pub const WORKSPACE_ACTIVE_W: u32 = 22;
pub const WORKSPACE_DOT: u32 = 8;
pub const WORKSPACE_DOT_GAP: i32 = 6;

/// Dock flutuante: distância da borda inferior da tela.
pub const DOCK_MARGIN_BOTTOM: i32 = 14;
/// Raio do fundo do dock.
pub const DOCK_RADIUS: u32 = 22;
/// Padding interno do dock (cima, direita, baixo, esquerda) —
/// o de baixo abriga o ponto de app aberto.
pub const DOCK_PADDING: (i32, i32, i32, i32) = (8, 10, 14, 10);
/// Espaço entre ícones do dock.
pub const DOCK_GAP: i32 = 10;
/// Azulejo de cada app no dock.
pub const DOCK_ICON_TILE: u32 = 44;
pub const DOCK_ICON_RADIUS: u32 = 12;
/// Glifo de traço dentro do azulejo.
pub const DOCK_ICON_GLYPH: u32 = 24;
/// Ponto de app aberto sob o azulejo.
pub const DOCK_RUNNING_DOT: u32 = 4;
/// Separador vertical antes de "Mostrar aplicativos".
pub const DOCK_SEPARATOR_W: u32 = 1;
pub const DOCK_SEPARATOR_H: u32 = 44;

/// Overview: busca no topo, centrada.
pub const OVERVIEW_SEARCH_W: u32 = 420;
pub const OVERVIEW_SEARCH_H: u32 = 40;
pub const OVERVIEW_SEARCH_RADIUS: u32 = 20;
/// Distância do topo até as miniaturas de workspace.
pub const OVERVIEW_WORKSPACES_TOP: i32 = 112;
/// Miniatura de workspace.
pub const OVERVIEW_WORKSPACE_W: u32 = 200;
pub const OVERVIEW_WORKSPACE_H: u32 = 112;
pub const OVERVIEW_WORKSPACE_RADIUS: u32 = 10;
pub const OVERVIEW_WORKSPACE_GAP: i32 = 16;
/// Anel de seleção (workspace ativo / janela focada).
pub const OVERVIEW_RING_W: u32 = 3;
/// Miniatura de janela (teto; encolhe para caber na largura).
pub const OVERVIEW_WINDOW_W: u32 = 440;
pub const OVERVIEW_WINDOW_H: u32 = 270;
pub const OVERVIEW_WINDOW_RADIUS: u32 = 10;
pub const OVERVIEW_WINDOW_GAP: i32 = 28;
/// Nome do app sob a miniatura.
pub const OVERVIEW_NAME_FONT_SIZE: f32 = 13.0;
/// Espaço entre miniaturas de workspace e as de janela.
pub const OVERVIEW_SECTION_GAP: i32 = 44;

/// Janela (decoração SSD do compositor — espelhado em
/// `polvo-compositor::decoration`, que não depende do shell).
pub const WINDOW_RADIUS: u32 = 12;
pub const WINDOW_TITLEBAR_HEIGHT: u32 = 44;
pub const WINDOW_CLOSE_DIAMETER: u32 = 26;
