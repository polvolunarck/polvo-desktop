//! Medidas do tema visual (mockups do usuário, px lógicos a
//! 1280×720 — etapa visual 2, ADR 0054). Todas as superfícies
//! do shell leem daqui e de `theme.rs` (cores): nenhum número
//! mágico espalhado por painel/dock/grade/popups. Em outras
//! resoluções as medidas são as mesmas px lógicos (a escala da
//! saída cuida do resto); só o que é proporcional (miniaturas
//! da overview, relógio de bloqueio) escala com a tela, com
//! teto nestas constantes. Espaçamentos são múltiplos de 4 e
//! alvos de toque têm pelo menos 36 px (exceto pílulas do
//! painel, 24, como no mockup).

// ---- Tipografia (Inter) ----
/// Painel e rótulos: 13/500.
pub const FONT_LABEL: f32 = 13.0;
/// Corpo: 14/400.
pub const FONT_BODY: f32 = 14.0;
/// Secundário: 12/400 (mínimo do tema).
pub const FONT_SECONDARY: f32 = 12.0;
/// Título de seção: 16/600.
pub const FONT_SECTION: f32 = 16.0;
/// Título de página: 22/600.
pub const FONT_PAGE: f32 = 22.0;
/// Relógio de bloqueio: 150/600 (encolhe para caber).
pub const FONT_LOCK_CLOCK: f32 = 150.0;
/// Data por extenso no bloqueio: 26/500.
pub const FONT_LOCK_DATE: f32 = 26.0;

// ---- Raios ----
pub const RADIUS_PANEL_PILL: u32 = 12;
pub const RADIUS_WINDOW: u32 = 12;
pub const RADIUS_NOTIFICATION: u32 = 14;
pub const RADIUS_POPUP: u32 = 20;
pub const RADIUS_DOCK: u32 = 22;
pub const RADIUS_TILE: u32 = 26;
pub const RADIUS_SLIDER: u32 = 18;
pub const RADIUS_SEARCH: u32 = 20;
pub const RADIUS_DOCK_ICON: u32 = 12;
pub const RADIUS_GRID_ICON: u32 = 18;

// ---- Painel ----
pub const PANEL_HEIGHT: u32 = 32;
pub const PANEL_PILL_HEIGHT: u32 = 24;
pub const PANEL_PILL_RADIUS: u32 = RADIUS_PANEL_PILL;
pub const PANEL_PADDING_X: i32 = 8;
pub const PANEL_FONT_SIZE: f32 = FONT_LABEL;
pub const PANEL_BATTERY_FONT_SIZE: f32 = FONT_SECONDARY;
pub const PANEL_ICON_SIZE: u32 = 16;
pub const PANEL_INDICATOR_GAP: i32 = 12;
/// Respiro interno das pílulas do painel (cada lado).
pub const PANEL_PILL_PADDING_X: i32 = 12;
/// Indicador de workspaces: pílula do ativo e círculos.
pub const WORKSPACE_ACTIVE_W: u32 = 22;
pub const WORKSPACE_DOT: u32 = 8;
pub const WORKSPACE_DOT_GAP: i32 = 6;

// ---- Dock ----
pub const DOCK_MARGIN_BOTTOM: i32 = 14;
pub const DOCK_RADIUS: u32 = RADIUS_DOCK;
/// Padding interno (cima, direita, baixo, esquerda) — o de
/// baixo abriga o ponto de app aberto.
pub const DOCK_PADDING: (i32, i32, i32, i32) = (8, 10, 14, 10);
pub const DOCK_GAP: i32 = 10;
pub const DOCK_ICON_TILE: u32 = 44;
pub const DOCK_ICON_RADIUS: u32 = RADIUS_DOCK_ICON;
pub const DOCK_ICON_GLYPH: u32 = 24;
pub const DOCK_RUNNING_DOT: u32 = 4;
pub const DOCK_SEPARATOR_W: u32 = 1;
pub const DOCK_SEPARATOR_H: u32 = 28;

// ---- Overview ----
pub const OVERVIEW_SEARCH_W: u32 = 420;
pub const OVERVIEW_SEARCH_H: u32 = 40;
pub const OVERVIEW_SEARCH_RADIUS: u32 = RADIUS_SEARCH;
pub const OVERVIEW_WORKSPACES_TOP: i32 = 112;
pub const OVERVIEW_WORKSPACE_W: u32 = 200;
pub const OVERVIEW_WORKSPACE_H: u32 = 112;
pub const OVERVIEW_WORKSPACE_RADIUS: u32 = 10;
pub const OVERVIEW_WORKSPACE_GAP: i32 = 16;
pub const OVERVIEW_RING_W: u32 = 3;
pub const OVERVIEW_WINDOW_W: u32 = 440;
pub const OVERVIEW_WINDOW_H: u32 = 270;
pub const OVERVIEW_WINDOW_RADIUS: u32 = 10;
pub const OVERVIEW_WINDOW_GAP: i32 = 28;
pub const OVERVIEW_NAME_FONT_SIZE: f32 = FONT_LABEL;
pub const OVERVIEW_SECTION_GAP: i32 = 44;

// ---- Janela (SSD do compositor, espelhado lá) ----
pub const WINDOW_RADIUS: u32 = RADIUS_WINDOW;
pub const WINDOW_TITLEBAR_HEIGHT: u32 = 44;
pub const WINDOW_CLOSE_DIAMETER: u32 = 26;

// ---- Componentes (widgets.rs) ----
/// Botão pílula do painel / de diálogo.
pub const BUTTON_PANEL_H: u32 = 24;
pub const BUTTON_DIALOG_H: u32 = 40;
/// Botão circular (configurações rápidas).
pub const CIRCULAR_BUTTON: u32 = 36;
/// Tile das configurações rápidas.
pub const QS_TILE_H: u32 = 52;
pub const QS_TILE_ICON: u32 = 20;
/// Slider (volume/brilho): trilha pílula sem bolinha.
pub const SLIDER_H: u32 = 36;
pub const SLIDER_ICON: u32 = 20;
/// Interruptor 44×24, bolinha de 20.
pub const SWITCH_W: u32 = 44;
pub const SWITCH_H: u32 = 24;
pub const SWITCH_KNOB: u32 = 20;
/// Campo de busca (grade/overview).
pub const SEARCH_W: u32 = 420;
pub const SEARCH_H: u32 = 40;
/// Padding e respiro internos dos popups.
pub const POPUP_PADDING: i32 = 16;
pub const POPUP_GAP: i32 = 14;
/// Sombra de popup/janela focada: 0 10 34 rgba(0,0,0,0.5).
pub const POPUP_SHADOW: (i32, u32, u8) = (10, 34, 128);
/// Sombra de janela desfocada: 0 6 22 rgba(0,0,0,0.35).
pub const WINDOW_SHADOW_UNFOCUSED: (i32, u32, u8) = (6, 22, 89);

// ---- Grade de aplicativos ----
pub const GRID_COLUMNS: u32 = 6;
pub const GRID_ICON: u32 = 72;
pub const GRID_ICON_GLYPH: u32 = 34;
pub const GRID_CELL_W: u32 = 150;
pub const GRID_ROW_H: u32 = 122;
pub const GRID_TOP: i32 = 120;
pub const GRID_SEARCH_TOP: i32 = 52;
/// Indicador de página: pílula ativa + bolinhas.
pub const GRID_PAGE_ACTIVE_W: u32 = 22;
pub const GRID_PAGE_DOT: u32 = 8;
pub const GRID_PAGE_GAP: i32 = 8;

// ---- Configurações rápidas ----
pub const QS_POPUP_W: u32 = 380;
pub const QS_POPUP_MARGIN_RIGHT: i32 = 8;
pub const QS_POPUP_TOP: i32 = 40;
pub const QS_TILE_GAP: i32 = 10;

// ---- Calendário e notificações ----
pub const DATE_MENU_W: u32 = 740;
pub const DATE_MENU_TOP: i32 = 40;
pub const DATE_MENU_CALENDAR_W: u32 = 352;
pub const DATE_MENU_GAP: i32 = 16;
pub const CALENDAR_DAY_CELL_H: u32 = 36;
pub const CALENDAR_DAY_CIRCLE: u32 = 32;
pub const NOTIFICATION_ICON: u32 = 36;
pub const NOTIFICATION_CARD_PADDING: i32 = 12;
pub const NOTIFICATION_CARD_GAP: i32 = 10;
/// Banner (toast) no topo da tela.
pub const BANNER_W: u32 = 420;
pub const BANNER_ICON: u32 = 40;
pub const BANNER_TOP: i32 = 40;

// ---- Lançador/busca ----
pub const RUNNER_W: u32 = 620;
pub const RUNNER_TOP: i32 = 150;
pub const RUNNER_FIELD_H: u32 = 52;
pub const RUNNER_ROW_H: u32 = 56;
pub const RUNNER_ICON: u32 = 40;
pub const RUNNER_PADDING: i32 = 12;
pub const RUNNER_SECTION_GAP: i32 = 12;
pub const RUNNER_SECTION_LABEL_H: i32 = 22;
pub const RUNNER_FOOTER_H: i32 = 28;
pub const RADIUS_RUNNER_CARD: u32 = 22;

// ---- Bloqueio/desbloqueio (espelhado no compositor) ----
/// Escurecimento do papel de parede: bloqueio / desbloquear.
pub const LOCK_DIM: f32 = 0.38;
pub const UNLOCK_DIM: f32 = 0.62;
pub const LOCK_AVATAR: u32 = 96;
pub const LOCK_PASSWORD_W: u32 = 320;
pub const LOCK_PASSWORD_H: u32 = 48;

// ---- Configurações (polvo-settings) ----
pub const SETTINGS_W: u32 = 1000;
pub const SETTINGS_H: u32 = 560;
pub const SETTINGS_SIDEBAR_W: u32 = 240;
pub const SETTINGS_ROW_H: u32 = 56;
pub const SETTINGS_MENU_ROW_H: u32 = 36;
pub const SETTINGS_CARD_W: u32 = 220;
pub const SETTINGS_CARD_H: u32 = 104;
pub const SETTINGS_ACCENT_CIRCLE: u32 = 36;
pub const SETTINGS_TITLEBAR_H: u32 = 46;
