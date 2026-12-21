//! Janela de Configurações (mockup SettingsApp, etapa
//! visual 2): janela clara 1000×560, barra #ebebeb, lateral
//! de 240 px #f1f1f1 com item ativo em tinta do destaque,
//! título de página 22/600, cartões Claro/Escuro (escolhido
//! com borda de 3 px), destaques em círculos de 36 px
//! (escolhido com anel de 2 px) e lista em cartão branco de
//! bordas #dcdcdc com linhas de 56 px.
//!
//! O modelo é puro e compartilhado: o app `polvo-settings`
//! desenha com ele numa janela xdg-toplevel e a captura de
//! evidência desenha a mesma cena. Aparência é completa
//! (tema/destaque/animações/segundos, gravados no
//! `polvo-config`); as outras páginas recebem linhas reais
//! dos snapshots do sistema — sem serviço, a linha diz
//! "Indisponível", nunca um controle falso.

use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};

use crate::icons::{Glyph, GlyphCache};
use crate::metrics;
use crate::theme::{accent_color, Theme, ACCENTS};
use crate::widgets;

/// Páginas da lateral (ordem do mockup).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Wifi,
    Bluetooth,
    Appearance,
    Wallpaper,
    Sound,
    Power,
    Keyboard,
    Mouse,
    Windows,
    About,
}

impl SettingsPage {
    pub fn title(&self) -> &'static str {
        match self {
            SettingsPage::Wifi => "Wi-Fi",
            SettingsPage::Bluetooth => "Bluetooth",
            SettingsPage::Appearance => "Aparência",
            SettingsPage::Wallpaper => "Fundo de tela",
            SettingsPage::Sound => "Som",
            SettingsPage::Power => "Energia",
            SettingsPage::Keyboard => "Teclado",
            SettingsPage::Mouse => "Mouse e touchpad",
            SettingsPage::Windows => "Janelas",
            SettingsPage::About => "Sobre",
        }
    }

    fn glyph(&self) -> Glyph {
        match self {
            SettingsPage::Wifi => Glyph::Wifi,
            SettingsPage::Bluetooth => Glyph::Bluetooth,
            SettingsPage::Appearance => Glyph::Moon,
            SettingsPage::Wallpaper => Glyph::Image,
            SettingsPage::Sound => Glyph::Volume,
            SettingsPage::Power => Glyph::Bolt,
            SettingsPage::Keyboard => Glyph::Keyboard,
            SettingsPage::Mouse => Glyph::Mouse,
            SettingsPage::Windows => Glyph::Grid,
            SettingsPage::About => Glyph::Help,
        }
    }

    pub const ALL: [SettingsPage; 10] = [
        SettingsPage::Wifi,
        SettingsPage::Bluetooth,
        SettingsPage::Appearance,
        SettingsPage::Wallpaper,
        SettingsPage::Sound,
        SettingsPage::Power,
        SettingsPage::Keyboard,
        SettingsPage::Mouse,
        SettingsPage::Windows,
        SettingsPage::About,
    ];
}

/// Controle de uma linha da lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowControl {
    None,
    /// Interruptor com id da ação (ex.: "wifi").
    Switch(bool, &'static str),
    /// Valor somente leitura à direita.
    Value(String),
}

/// Linha da lista (56 px).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsRow {
    pub title: String,
    pub detail: String,
    pub control: RowControl,
}

impl SettingsRow {
    pub fn value(title: &str, detail: &str, value: &str) -> Self {
        Self {
            title: title.to_string(),
            detail: detail.to_string(),
            control: RowControl::Value(value.to_string()),
        }
    }

    pub fn switch(title: &str, detail: &str, on: bool, id: &'static str) -> Self {
        Self {
            title: title.to_string(),
            detail: detail.to_string(),
            control: RowControl::Switch(on, id),
        }
    }

    pub fn plain(title: &str, detail: &str) -> Self {
        Self {
            title: title.to_string(),
            detail: detail.to_string(),
            control: RowControl::None,
        }
    }
}

/// Estado exibido (o app preenche com valores reais).
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub page: SettingsPage,
    pub dark_mode: bool,
    /// Nome do destaque no `polvo-config` ("blue", …).
    pub accent: String,
    pub animations: bool,
    pub show_seconds: bool,
    /// Linhas da página atual (fora de Aparência).
    pub rows: Vec<SettingsRow>,
    /// Mensagem de estado/erro honesta no rodapé.
    pub status: Option<String>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            page: SettingsPage::Appearance,
            dark_mode: true,
            accent: "blue".to_string(),
            animations: true,
            show_seconds: false,
            rows: Vec::new(),
            status: None,
        }
    }
}

/// Resultado de um clique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsHit {
    Page(SettingsPage),
    DarkMode(bool),
    Accent(&'static str),
    ToggleAnimations,
    ToggleSeconds,
    Row(&'static str),
    None,
}

struct Layout {
    titlebar: Option<Rect>,
    sidebar: Rect,
    content_x: i32,
    content_w: i32,
    title_y: i32,
    sidebar_items: Vec<Rect>,
    theme_cards: [Rect; 2],
    accent_circles: Vec<Rect>,
    list: Rect,
    rows: Vec<Rect>,
}

fn layout(state: &SettingsState, width: u32, height: u32, titlebar: bool) -> Layout {
    let bar_h = if titlebar {
        metrics::SETTINGS_TITLEBAR_H as i32
    } else {
        0
    };
    let sidebar_w = metrics::SETTINGS_SIDEBAR_W as i32;
    let sidebar = Rect::new(0, bar_h, sidebar_w as u32, height - bar_h as u32);
    let mut sidebar_items = Vec::with_capacity(10);
    for i in 0..10 {
        sidebar_items.push(Rect::new(
            12,
            bar_h + 16 + i * 44,
            (sidebar_w - 24) as u32,
            40,
        ));
    }
    let content_x = sidebar_w + 32;
    let content_w = (width as i32 - content_x - 32).clamp(200, 640);
    let title_y = bar_h + 28;
    let cards_y = title_y + 44;
    let card_w = metrics::SETTINGS_CARD_W as i32;
    let theme_cards = [
        Rect::new(content_x, cards_y, card_w as u32, metrics::SETTINGS_CARD_H),
        Rect::new(
            content_x + card_w + 16,
            cards_y,
            card_w as u32,
            metrics::SETTINGS_CARD_H,
        ),
    ];
    let accent_y = cards_y + metrics::SETTINGS_CARD_H as i32 + 44;
    let accent_circles = (0..ACCENTS.len())
        .map(|i| {
            Rect::new(
                content_x + i as i32 * (metrics::SETTINGS_ACCENT_CIRCLE as i32 + 14),
                accent_y,
                metrics::SETTINGS_ACCENT_CIRCLE,
                metrics::SETTINGS_ACCENT_CIRCLE,
            )
        })
        .collect();
    let list_y = if state.page == SettingsPage::Appearance {
        accent_y + metrics::SETTINGS_ACCENT_CIRCLE as i32 + 28
    } else {
        cards_y
    };
    let row_count = if state.page == SettingsPage::Appearance {
        2
    } else {
        state.rows.len().max(1)
    };
    let list = Rect::new(
        content_x,
        list_y,
        content_w as u32,
        metrics::SETTINGS_ROW_H * row_count as u32,
    );
    let rows = (0..row_count)
        .map(|i| {
            Rect::new(
                content_x,
                list_y + i as i32 * metrics::SETTINGS_ROW_H as i32,
                content_w as u32,
                metrics::SETTINGS_ROW_H,
            )
        })
        .collect();
    Layout {
        titlebar: if titlebar {
            Some(Rect::new(0, 0, width, metrics::SETTINGS_TITLEBAR_H))
        } else {
            None
        },
        sidebar,
        content_x,
        content_w,
        title_y,
        sidebar_items,
        theme_cards,
        accent_circles,
        list,
        rows,
    }
}

fn draw_row(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    theme: &Theme,
    rect: Rect,
    row: &SettingsRow,
    last: bool,
) {
    scene.text(
        &row.title,
        rect.x + 16,
        rect.y + 10,
        TextStyle::new(metrics::FONT_BODY, theme.settings_text).weight(FontWeight::Medium),
        None,
    );
    if !row.detail.is_empty() {
        scene.text(
            &row.detail,
            rect.x + 16,
            rect.y + 32,
            TextStyle::new(metrics::FONT_SECONDARY, theme.settings_text_dim),
            None,
        );
    }
    match &row.control {
        RowControl::Switch(on, _) => {
            widgets::switch(
                scene,
                theme,
                Rect::new(
                    rect.x + rect.width as i32 - 16 - metrics::SWITCH_W as i32,
                    rect.y + (metrics::SETTINGS_ROW_H as i32 - metrics::SWITCH_H as i32) / 2,
                    metrics::SWITCH_W,
                    metrics::SWITCH_H,
                ),
                *on,
            );
        }
        RowControl::Value(value) => {
            let (w, _) = renderer.measure_text(value, metrics::FONT_BODY);
            scene.text(
                value,
                rect.x + rect.width as i32 - 16 - w as i32,
                rect.y + (metrics::SETTINGS_ROW_H as i32 - metrics::FONT_BODY as i32) / 2,
                TextStyle::new(metrics::FONT_BODY, theme.settings_text_dim),
                None,
            );
        }
        RowControl::None => {}
    }
    if !last {
        scene.fill_rect(
            Rect::new(
                rect.x + 16,
                rect.y + rect.height as i32 - 1,
                rect.width - 32,
                1,
            ),
            theme.settings_border,
            0,
        );
    }
}

/// Cena da janela. `titlebar` desenha a barra clara (na
/// captura); ao vivo a barra é SSD do compositor e o app
/// pede só o conteúdo.
pub fn scene(
    state: &SettingsState,
    width: u32,
    height: u32,
    titlebar: bool,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
) -> Scene {
    let theme = Theme::from_config("light", &state.accent);
    let l = layout(state, width, height, titlebar);
    let mut scene = Scene::new();
    scene.clear(theme.window_bg);
    scene.fill_rect(Rect::new(0, 0, width, height), theme.window_bg, 0);
    if let Some(bar) = l.titlebar {
        scene.fill_rect(bar, theme.window_bar_bg, 0);
        widgets::centered_text(
            &mut scene,
            renderer,
            bar,
            "Configurações",
            metrics::FONT_LABEL,
            FontWeight::Semibold,
            theme.settings_text,
        );
        for (i, glyph) in [Glyph::Minus, Glyph::Square, Glyph::Close]
            .iter()
            .enumerate()
        {
            let rect = Rect::new(
                width as i32 - 12 - (3 - i as i32) * 36,
                (metrics::SETTINGS_TITLEBAR_H as i32 - 28) / 2,
                28,
                28,
            );
            let img = glyphs.glyph(*glyph, theme.settings_text_dim, 14);
            scene.image(Rect::new(rect.x + 7, rect.y + 7, 14, 14), img, 1.0);
        }
    }
    // Lateral.
    scene.fill_rect(l.sidebar, theme.settings_sidebar_bg, 0);
    for (page, rect) in SettingsPage::ALL.iter().zip(l.sidebar_items.iter()) {
        let active = *page == state.page;
        if active {
            scene.fill_rect(*rect, theme.settings_active_bg, 10);
        }
        let color = if active {
            theme.settings_active_text
        } else {
            theme.settings_text
        };
        let img = glyphs.glyph(page.glyph(), color, 18);
        scene.image(Rect::new(rect.x + 12, rect.y + 11, 18, 18), img, 1.0);
        scene.text(
            page.title(),
            rect.x + 42,
            rect.y + (40 - metrics::FONT_BODY as i32) / 2,
            TextStyle::new(metrics::FONT_BODY, color).weight(if active {
                FontWeight::Semibold
            } else {
                FontWeight::Regular
            }),
            None,
        );
    }
    // Título da página.
    scene.text(
        state.page.title(),
        l.content_x,
        l.title_y,
        TextStyle::new(metrics::FONT_PAGE, theme.settings_text).weight(FontWeight::Semibold),
        None,
    );
    if state.page == SettingsPage::Appearance {
        // Cartões Claro/Escuro.
        for (i, (label, dark)) in [("Claro", false), ("Escuro", true)].iter().enumerate() {
            let card = l.theme_cards[i];
            let selected = state.dark_mode == *dark;
            if selected {
                scene.fill_rect(card, theme.accent, 16);
            }
            let inner = if selected { card.inflate(-3, -3) } else { card };
            let (bg, bar, text) = if *dark {
                (
                    Color::rgb(0x1d, 0x1d, 0x23),
                    Color::rgb(0x2a, 0x2a, 0x32),
                    Color::rgb(0xff, 0xff, 0xff),
                )
            } else {
                (
                    Color::rgb(0xff, 0xff, 0xff),
                    Color::rgb(0xeb, 0xeb, 0xeb),
                    theme.settings_text,
                )
            };
            scene.fill_rect(inner, bg, 14);
            scene.fill_rect(
                Rect::new(inner.x + 16, inner.y + 14, inner.width - 32, 16),
                bar,
                8,
            );
            scene.fill_rect(
                Rect::new(inner.x + 16, inner.y + 42, 72, 10),
                theme.accent,
                5,
            );
            scene.text(
                label,
                inner.x + 16,
                inner.y + inner.height as i32 - 30,
                TextStyle::new(metrics::FONT_BODY, text).weight(FontWeight::Semibold),
                None,
            );
            if selected {
                let check = Rect::new(inner.x + inner.width as i32 - 36, inner.y + 12, 24, 24);
                scene.fill_rect(check, theme.accent, 12);
                let img = glyphs.glyph(Glyph::Check, theme.accent_text, 14);
                scene.image(Rect::new(check.x + 5, check.y + 5, 14, 14), img, 1.0);
            }
        }
        // Destaques.
        let label_y = l.theme_cards[0].y + metrics::SETTINGS_CARD_H as i32 + 16;
        scene.text(
            "Cor de destaque",
            l.content_x,
            label_y,
            TextStyle::new(metrics::FONT_BODY, theme.settings_text).weight(FontWeight::Medium),
            None,
        );
        for (name, rect) in ACCENTS.iter().zip(l.accent_circles.iter()) {
            if *name == state.accent {
                scene.fill_rect(rect.inflate(4, 4), theme.settings_text, 22);
                scene.fill_rect(rect.inflate(2, 2), Color::rgb(0xff, 0xff, 0xff), 20);
            }
            scene.fill_rect(
                *rect,
                accent_color(name, true),
                metrics::SETTINGS_ACCENT_CIRCLE / 2,
            );
        }
    }
    // Lista em cartão branco.
    scene.fill_rect(l.list.inflate(1, 1), theme.settings_border, 15);
    scene.fill_rect(l.list, theme.settings_card_bg, 14);
    let rows: Vec<SettingsRow> = if state.page == SettingsPage::Appearance {
        vec![
            SettingsRow::switch(
                "Animações",
                "Transições curtas da interface",
                state.animations,
                "animations",
            ),
            SettingsRow::switch(
                "Segundos no relógio",
                "Mostrar segundos no painel",
                state.show_seconds,
                "seconds",
            ),
        ]
    } else if state.rows.is_empty() {
        vec![SettingsRow::plain(
            "Indisponível",
            "Sem serviço nesta sessão",
        )]
    } else {
        state.rows.clone()
    };
    for (i, (rect, row)) in l.rows.iter().zip(rows.iter()).enumerate() {
        draw_row(
            &mut scene,
            renderer,
            &theme,
            *rect,
            row,
            i + 1 == rows.len(),
        );
    }
    if let Some(status) = &state.status {
        scene.text(
            status,
            l.content_x,
            (l.list.y + l.list.height as i32 + 16).min(height as i32 - 28),
            TextStyle::new(metrics::FONT_SECONDARY, theme.settings_text_dim),
            None,
        );
    }
    let _ = l.content_w;
    scene
}

/// Clique em (x, y) na janela.
pub fn hit_test(
    state: &SettingsState,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    titlebar: bool,
) -> SettingsHit {
    let l = layout(state, width, height, titlebar);
    for (page, rect) in SettingsPage::ALL.iter().zip(l.sidebar_items.iter()) {
        if rect.contains(x, y) {
            return SettingsHit::Page(*page);
        }
    }
    if state.page == SettingsPage::Appearance {
        if l.theme_cards[0].contains(x, y) {
            return SettingsHit::DarkMode(false);
        }
        if l.theme_cards[1].contains(x, y) {
            return SettingsHit::DarkMode(true);
        }
        for (name, rect) in ACCENTS.iter().zip(l.accent_circles.iter()) {
            if rect.inflate(4, 4).contains(x, y) {
                return SettingsHit::Accent(name);
            }
        }
        if l.rows[0].contains(x, y) {
            return SettingsHit::ToggleAnimations;
        }
        if l.rows[1].contains(x, y) {
            return SettingsHit::ToggleSeconds;
        }
        return SettingsHit::None;
    }
    for (rect, row) in l.rows.iter().zip(state.rows.iter()) {
        if rect.contains(x, y) {
            if let RowControl::Switch(_, id) = row.control {
                return SettingsHit::Row(id);
            }
        }
    }
    SettingsHit::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    #[test]
    fn appearance_scene_matches_mockup() {
        let state = SettingsState::default();
        let mut r = SoftwareRenderer::new(1000, 560).unwrap();
        let mut glyphs = GlyphCache::new();
        let s = scene(&state, 1000, 560, true, &mut r, &mut glyphs);
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for expected in [
            "Configurações",
            "Aparência",
            "Wi-Fi",
            "Mouse e touchpad",
            "Claro",
            "Escuro",
            "Cor de destaque",
            "Animações",
        ] {
            assert!(texts.iter().any(|t| t == expected), "faltou {expected}");
        }
        // Lateral 240 #f1f1f1 e cartão escuro escolhido com
        // borda de destaque.
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { rect, color, .. }
                if rect.width == 240 && *color == Color::rgb(0xf1, 0xf1, 0xf1)
        )));
        let theme = Theme::from_config("light", "blue");
        assert_eq!(theme.accent, Color::rgb(0x35, 0x64, 0xd6));
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { rect, color, radius: 16 }
                if rect.width == 220 && rect.height == 104 && *color == theme.accent
        )));
    }

    #[test]
    fn hit_test_pages_cards_accents_switches() {
        let state = SettingsState::default();
        let l = layout(&state, 1000, 560, true);
        let wifi = l.sidebar_items[0];
        assert_eq!(
            hit_test(&state, wifi.x + 20, wifi.y + 20, 1000, 560, true),
            SettingsHit::Page(SettingsPage::Wifi)
        );
        let claro = l.theme_cards[0];
        assert_eq!(
            hit_test(&state, claro.x + 20, claro.y + 20, 1000, 560, true),
            SettingsHit::DarkMode(false)
        );
        let teal = l.accent_circles[1];
        assert_eq!(
            hit_test(&state, teal.x + 18, teal.y + 18, 1000, 560, true),
            SettingsHit::Accent("teal")
        );
        let row = l.rows[0];
        assert_eq!(
            hit_test(&state, row.x + 100, row.y + 28, 1000, 560, true),
            SettingsHit::ToggleAnimations
        );
    }
}
